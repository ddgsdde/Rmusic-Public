import Foundation

func providerPlaylistExactTotal(_ response: JSONValue, provider: String, page: Int) -> Int? {
    guard case .number(let total) = response["total"], total >= 0,
          total <= Double(Int32.max), total.rounded() == total else { return nil }
    if case .bool(let known) = response["total_known"] { return known ? Int(total) : nil }
    // Legacy plugins sometimes expose an offset or page count, not a playlist length.
    if response["next_page"] != .null && total <= Double(response["items"].array.count) { return nil }
    if provider == "applemusic" && page > 1 { return nil }
    return Int(total)
}

// Cloud mixes can change between rendering and a second GET, even with the same ID.
// Retain only the ordered IDs and cursor metadata for the pages the user actually saw.
struct DisplayedPlaylistPages {
    private(set) var pages: [Int: JSONValue] = [:]

    mutating func record(_ response: JSONValue, page: Int) {
        pages = pages.filter { $0.key < page }
        guard case .object(let fields) = response, case .array(let items) = response["items"] else { return }
        var snapshot = fields.filter { ["playlist_id", "total", "total_known", "next_page"].contains($0.key) }
        snapshot["items"] = .array(items.map { .object(["id": $0["id"]]) })
        pages[page] = .object(snapshot)
    }
}

struct ProviderPlaylistRequest {
    let id = UUID()
    let provider: String
    let playlist: String
    let session: UUID
    let zoneID: String
    let displayed: DisplayedPlaylistPages
    let page: Int
    var append = false
    var selection: (row: Int, trackID: String)?

    @MainActor func submit(to store: MusicStore, current: () -> Bool, progress: (Int, Int?) -> Void) async throws {
        func checkTarget() throws {
            try Task.checkCancellation()
            guard current(), store.sessionID == session, store.selectedZoneID == zoneID else { throw CancellationError() }
        }
        try checkTarget()
        guard let zone = store.zone else { throw RuntimeFailure(message: "先选择播放音区。") }
        guard displayed.pages[page] != nil else { throw RuntimeFailure(message: "请先刷新歌单。") }
        try await store.requireUngrouped(zone.id)
        try checkTarget()
        var start: Int? = selection == nil ? 0 : nil
        let ids = try await collectProviderPlaylistIDs(provider, playlist: playlist, store: store, displayed: displayed, visit: { number, offset, rows in
            guard let selection, number == page else { return }
            guard rows.indices.contains(selection.row), rows[selection.row]["id"].text == selection.trackID else {
                throw RuntimeFailure(message: "歌曲位置已变化，请刷新歌单后再试。")
            }
            start = offset + selection.row
        }, progress: progress)
        try checkTarget()
        guard !ids.isEmpty else { throw RuntimeFailure(message: "歌单中还没有歌曲。") }
        if append {
            _ = try await store.api("/zones/\(zone.id.pathComponentEncoded)/queue", method: "POST", body: .object(["track_ids": .array(ids)]))
            store.scheduleZoneEventRefresh()
            return
        }
        guard let start, ids.indices.contains(start) else { throw RuntimeFailure(message: "请刷新歌单后再试。") }
        try await store.startQueuePlayback(["track_ids": .array(ids), "queue_index": .number(Double(start)),
                                            "shuffle": .bool(false)], on: zone, index: start)
    }
}

@MainActor
func collectProviderPlaylistIDs(_ provider: String, playlist: String, store: MusicStore, displayed: DisplayedPlaylistPages = .init(), visit: ((Int, Int, [JSONValue]) throws -> Void)? = nil, progress: (Int, Int?) -> Void) async throws -> [JSONValue] {
    let session = store.sessionID
    let maxTracks = 10_000
    let maxPages = 1_000
    var ids: [JSONValue] = [], page = 1, expected: Int?
    var pageLocalTotals = false
    while true {
        try Task.checkCancellation()
        guard session == store.sessionID else { throw CancellationError() }
        let result: JSONValue
        if let visible = displayed.pages[page] {
            result = visible
        } else {
            result = try await store.api("/providers/\(provider.pathComponentEncoded)/playlists/\(playlist.pathComponentEncoded)/tracks?page=\(page)")
        }
        try Task.checkCancellation()
        guard session == store.sessionID else { throw CancellationError() }
        guard case .object(let fields) = result, fields["next_page"] != nil,
              result["playlist_id"].string == playlist, case .number(let total) = result["total"],
              total >= 0, total <= Double(Int32.max), total.rounded() == total else {
            throw RuntimeFailure(message: "歌单分页信息不完整，未改变播放队列。")
        }
        let exact = providerPlaylistExactTotal(result, provider: provider, page: page)
        if page == 1 && exact == nil { pageLocalTotals = true }
        if let declared = exact, !pageLocalTotals || result["total_known"] == .bool(true) {
            guard declared <= maxTracks else { throw RuntimeFailure(message: "歌单超过一万首，未改变播放队列。") }
            if let expected, expected != declared { throw RuntimeFailure(message: "读取期间云端歌单发生变化，请刷新后重试。") }
            expected = declared
        }
        guard case .array(let items) = result["items"] else { throw RuntimeFailure(message: "音源未提供曲目分页。") }
        let cursor = try ProviderPagination(page: page, response: result)
        let count = ids.count + items.count
        guard count <= maxTracks, count <= (expected ?? maxTracks),
              items.allSatisfy({ $0["id"].string?.isEmpty == false }) else {
            throw RuntimeFailure(message: "歌单曲目分页无效，未改变播放队列。")
        }
        if cursor.next != nil {
            let hasMoreTracks = expected.map { count < $0 } ?? true
            guard page < maxPages, hasMoreTracks else {
                throw RuntimeFailure(message: "音源分页没有完整结束，未改变播放队列。")
            }
        } else if let expected, count != expected {
            throw RuntimeFailure(message: "音源返回的歌曲数量不完整，未改变播放队列。")
        }
        try visit?(page, ids.count, items)
        ids.append(contentsOf: items.map { $0["id"] })
        if let next = cursor.next {
            progress(count, expected)
            page = next
        } else {
            guard page >= (displayed.pages.keys.max() ?? 1) else {
                throw RuntimeFailure(message: "歌单分页已变化，请刷新后重试。")
            }
            progress(count, count)
            return ids
        }
    }
}
