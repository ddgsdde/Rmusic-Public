import Foundation

extension MusicStore {
    func openRelated(_ track: Track, kind: String = "album") {
        Task { await perform {
            let refs = try await catalogReferences(track, album: kind == "album", artistIndex: 0)
            guard refs.count == 1 else { throw RuntimeFailure(message: "请直接点击对应歌手的名字。") }
            await openCatalogReference(refs[0], track: track, album: kind == "album")
        } }
    }
    func enqueue(_ track: Track) async {
        await enqueue([track])
    }
    func enqueue(_ tracks: [Track], next: Bool = false) async {
        await perform { try await appendTracks(tracks, next: next) }
    }
    func appendTracks(_ tracks: [Track], next: Bool) async throws {
        guard !tracks.isEmpty else { return }
        guard let zone else { throw RuntimeFailure(message: "先启用并选择声音设备。") }
        let owner = sessionID
        try await requireUngrouped(zone.id)
        try Task.checkCancellation()
        guard owner == sessionID, self.zone?.id == zone.id else { throw CancellationError() }
        if outputs.roaming { travel.remember(tracks) }
        var body: [String: JSONValue] = ["track_ids": .array(tracks.map { .string($0.id) })]
        if next { body["play_next"] = .bool(true) }
        _ = try await api("/zones/\(zone.id.pathComponentEncoded)/queue?view=state", method: "POST", body: .object(body))
        try await refreshZones()
    }
    func playNext(_ track: Track) async {
        await enqueue([track], next: true)
    }
    func reorderQueue(_ original: Zone, from: Int, to: Int) async {
        let order = movedTrackIDs(Array(original.queue.indices).map(String.init), from: from, to: to).compactMap(Int.init)
        await commitQueueOrder(original, order: order)
    }
    func commitQueueOrder(_ original: Zone, order: [Int]) async {
        await perform {
            try await requireUngrouped(original.id)
            _ = try await api("/zones/\(original.id.pathComponentEncoded)/queue/reorder?view=state", method: "POST", body: .object([
                "expected_queue": .array(original.queue.map { .string($0.id) }),
                "expected_playback_id": original.playback_id.map(JSONValue.string) ?? .null,
                "order": .array(order.map { .number(Double($0)) }),
            ]))
            try await refreshZones()
        }
    }
    func playList(_ tracks: [Track], starting id: String? = nil, onlineRadio: String? = nil, at row: Int? = nil, continuation: JSONValue? = nil) async {
        await perform {
            guard let zone, !tracks.isEmpty else { throw RuntimeFailure(message: "先启用并选择声音设备。") }
            if onlineRadio != nil && outputs.roaming && zone.id.hasPrefix("travel-") {
                throw RuntimeFailure(message: "外出本机队列暂不支持在线电台。")
            }
            try await requireUngrouped(zone.id)
            if outputs.roaming {travel.remember(tracks)}
            let index = row ?? tracks.firstIndex { $0.id == id } ?? 0
            var queue: [String: JSONValue] = ["track_ids": .array(tracks.map { .string($0.id) }), "shuffle": .bool(false)]
            if let onlineRadio { queue["online_radio"] = .string(onlineRadio) }
            else { queue["queue_index"] = .number(Double(index)) }
            if let continuation { queue["artist_continuation"] = continuation }
            try await startQueuePlayback(queue, on: zone, index: index)
        }
    }
    func startQueuePlayback(_ queue: [String: JSONValue], on zone: Zone, index: Int) async throws {
        let owner = sessionID
        let route = "/zones/\(zone.id.pathComponentEncoded)"
        let state = try await api(route + "/queue?view=state", method: "PUT", body: .object(queue))
        try Task.checkCancellation()
        guard owner == sessionID, selectedZoneID == zone.id else { return }
        let alreadyPlaying = queue["queue_index"] != nil && state["status"].text == "playing"
            && state["queue_index"].integer == index && state["playback_id"].string != nil
        if !alreadyPlaying {
            _ = try await api(route + "/play", method: "POST", body: .object(["queue_index": .number(Double(index))]))
        }
        guard owner == sessionID else { return }
        scheduleZoneEventRefresh()
    }
    func startRadio(_ track: Track) async {
        await perform {
            guard let zone else { throw RuntimeFailure(message: "请先选择播放设备。") }
            _ = try await api("/zones/\(zone.id.pathComponentEncoded)", method: "PATCH", body: .object([
                "repeat": .string("off"),
                "autoplay": .object(["enabled": .bool(true), "source": .string("local"), "fallback_local": .bool(true)])
            ]))
            await playList([track])
        }
    }
    func openAlbumID(_ id: String, name: String) async {
        if albumID != id { rememberCatalogOrigin() }
        catalogAnchor = nil; detailTrack = nil
        artistID = nil; artistName = nil; libraryQueryOverride = ""; albumID = id; albumName = name; page = 0; showLibrary = true
    }
}
