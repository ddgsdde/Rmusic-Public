import Foundation
import Observation

struct PlaylistEntry: Identifiable {
    let value: JSONValue
    let cloud: Bool
    var id: String { "\(cloud):\(value["source"].text):\(value["account_context"].text):\(value["id"].text)" }
    var provider: String { cloud ? value["source"].text : value["sync"]["provider"].text }
    var artwork: Track? {
        guard let source = value["cover_url"].string, !source.isEmpty else { return nil }
        // A cloud directory cover is independent of locally imported track IDs.
        return Track(id: "playlist:\(id)", title: value["name"].text, artist: "", album: "", duration: 0, format: "", sample_rate: 0, bit_depth: 0, cover_url: source)
    }
}

@MainActor @Observable
final class PlaylistCatalog {
    var local: [JSONValue] = []
    var cloud: [JSONValue] = []
    var providers: [JSONValue] = []
    var loading = false
    var error: String?
    @ObservationIgnored private var revision = UUID()
    @ObservationIgnored private var owner: UUID?
    func load(_ store: MusicStore) async {
        let session = store.sessionID, request = UUID(); revision = request
        if owner != session { local = []; cloud = []; providers = []; error = nil; owner = session }
        loading = true
        defer { if revision == request { loading = false } }
        do {
            let lists = try await store.api("/playlists")
            let directory: JSONValue = store.user["role"].text == "external" ? .object(["items": .array([])]) : try await store.api("/playlist-directory")
            let plugins = try await store.api("/plugins")
            try Task.checkCancellation()
            guard session == store.sessionID, revision == request else { return }
            local = lists["items"].array; cloud = directory["items"].array
            providers = store.user["role"].text == "external" ? [] : plugins["items"].array.filter { $0["enabled"].boolean && $0["capabilities"].array.contains { ["playlists", "favorites"].contains($0.text) } }
            error = nil
        } catch is CancellationError {} catch {
            guard session == store.sessionID, revision == request else { return }
            self.error = error.localizedDescription
            await store.handle(error)
        }
    }
    func name(_ id: String) -> String { providers.first { $0["id"].text == id }?["name"].text ?? (id.isEmpty ? "本地歌单" : id) }
    func entries(source: String) -> [PlaylistEntry] {
        Self.entries(local: local, cloud: cloud, source: source)
    }
    static func entries(local: [JSONValue], cloud: [JSONValue], source: String) -> [PlaylistEntry] {
        let own = local.filter { source == "all" || source == "local" || $0["sync"]["provider"].text == source }
        let remote = cloud.filter { item in
            (source == "all" || source == item["source"].text) && !local.contains { bound in
                bound["sync"]["provider"].text == item["source"].text && bound["sync"]["playlist_id"].text == item["id"].text && bound["sync"]["account_context"].text == item["account_context"].text
            }
        }
        return own.map { PlaylistEntry(value: $0, cloud: false) } + remote.map { PlaylistEntry(value: $0, cloud: true) }
    }
}

extension MusicStore {
    func playPlaylist(_ id: String, sort: String = "default", starting trackID: String? = nil, pageOffset: Int = 0, row: Int = 0) async {
        await perform {
            let session = sessionID
            guard let zone else { throw RuntimeFailure(message: "先选择播放音区。") }
            try await requireUngrouped(zone.id)
            let path = "/playlists/\(id.pathComponentEncoded)"
            let ids: [JSONValue]
            let index: Int
            if trackID == nil && sort == "default" {
                ids = try await api(path)["track_ids"].array
                index = 0
            } else {
                var collected: [JSONValue] = []
                var startingIndex: Int?
                var total: Int?
                let pageSize = 100
                var offset = 0
                repeat {
                    let page = try await api(path + "/tracks?limit=\(pageSize)&offset=\(offset)&sort=\(sort.pathComponentEncoded)&view=compact")
                        .decode(TrackPage.self)
                    try Task.checkCancellation()
                    guard session == sessionID, zone.id == selectedZoneID else { return }
                    guard page.total <= 10_000 else { throw RuntimeFailure(message: "播放列表不能超过一万首。") }
                    guard total == nil || total == page.total else { throw RuntimeFailure(message: "歌单已变化，请刷新后再播放。") }
                    total = page.total
                    if let trackID, offset == pageOffset {
                        guard page.items.indices.contains(row), page.items[row].id == trackID else {
                            throw RuntimeFailure(message: "歌曲位置已变化，请刷新歌单后再播放。")
                        }
                        startingIndex = collected.count + row
                    }
                    collected += page.items.map { .string($0.id) }
                    offset += pageSize
                } while offset < (total ?? 0)
                guard trackID == nil || startingIndex != nil else { throw RuntimeFailure(message: "歌曲已移出歌单。") }
                ids = collected
                index = startingIndex ?? 0
            }
            try Task.checkCancellation()
            guard session == sessionID, zone.id == selectedZoneID else { return }
            guard !ids.isEmpty else { throw RuntimeFailure(message: "歌单中还没有歌曲。") }
            guard ids.count <= 10_000 else { throw RuntimeFailure(message: "播放列表不能超过一万首。") }
            try await startQueuePlayback([
                "track_ids": .array(ids), "queue_index": .number(Double(index)),
            ], on: zone, index: index)
        }
    }
}
