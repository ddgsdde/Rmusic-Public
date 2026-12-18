import Foundation
import Testing
@testable import RMusicKit

@Test func colonFractionLyricsRemainVisibleAndUseRealTiming() {
    let lines = parseLyrics("[00:00:00]纯音乐\n[00:12:25]正文\n[00:13:125]下一句", translation: "[00:12.25]Translation")
    #expect(lines.map(\.text) == ["纯音乐", "正文", "下一句"])
    #expect(lines.map(\.time) == [0, 12.25, 13.125])
    #expect(lines[1].translation == "Translation")
}

@Test func fragmentedLargeRuntimeRepliesAndMultipleFramesAreDecodedOnce() throws {
    let reader = RuntimeResponseReader()
    let payload = String(repeating: "x", count: 1_048_576)
    let bytes = Data(("{\"id\":\"large\",\"result\":\"" + payload + "\"}\n{\"id\":\"small\",\"result\":true}\n").utf8)
    var results: [RuntimeResponse] = []
    for start in stride(from: 0, to: bytes.count, by: 4096) {
        results += try reader.read(bytes.subdata(in: start..<min(start+4096, bytes.count))).get()
    }
    #expect(results.map(\.id) == ["large", "small"])
    #expect(results[0].result?.string?.count == payload.count)
    #expect(try reader.read(Data("{\"id\":\"next\"}\n".utf8)).get().first?.id == "next")
    // Exercise complete frames followed by a surviving fragment repeatedly, including
    // after the large frame. Compaction must preserve exactly the pending suffix.
    for i in 0..<256 {
        let head = Data("{\"id\":\"\(i)\"}\n{\"id\":\"fragment".utf8)
        #expect(try reader.read(head).get().first?.id == String(i))
        #expect(try reader.read(Data("\"}\n".utf8)).get().first?.id == "fragment")
    }
    let oversized = RuntimeResponseReader()
    #expect(throws: RuntimeFailure.self) { try oversized.read(Data(repeating: 32, count: 8*1024*1024+1)).get() }
}

@Test func runtimeWireParsingKeepsBooleansNumbersNullsAndUnicodeDistinct() throws {
    let reply = try RuntimeResponseReader().read(Data(#"{"id":"types","result":{"boolean":true,"zero":0,"one":1,"fraction":1.25,"unicode":"封面🎵","null":null,"array":[false,2]}}"#.utf8) + Data([10])).get()
    let result = try #require(reply.first?.result)
    #expect(result["boolean"].boolean)
    #expect(result["zero"].number == 0 && result["one"].number == 1)
    #expect(result["fraction"].number == 1.25 && result["unicode"].string == "封面🎵")
    #expect(result["null"].string == nil && result["array"].array.count == 2)
    #expect(throws: DecodingError.self) { try result["one"].decode(Bool.self) }
    #expect(throws: DecodingError.self) { try result["boolean"].decode(Int.self) }
}

@Test func savedSourceParametersTakePriorityOverAnUnverifiedPlatformHint() throws {
    let track = try JSONDecoder().decode(Track.self, from: Data(#"{"id":"source","title":"Song","artist":"Artist","album":"Album","duration":5,"source":"provider","format":"unknown","sample_rate":0,"bit_depth":0,"provider_data":{"quality_hint":{"label":"FLAC 无损"},"source_audio":{"verified":true,"format":"flac","sample_rate":44100,"bit_depth":16}}}"#.utf8))
    #expect(track.quality == "FLAC · 16 bit · 44.1 kHz")
    #expect(track.formatLabel == "FLAC")
}

@Test func onlineMediaHidesLoggedOutProvidersAndPreservesPlaylistArtwork() throws {
    let data = Data(#"[{"id":"qqmusic","enabled":true,"authenticated":false,"capabilities":["search"]},{"id":"applemusic","enabled":true,"authenticated":true,"capabilities":["recommendations"]},{"id":"public","enabled":true,"capabilities":["search"]},{"id":"extension","kind":"extension","enabled":true,"capabilities":["search"]}]"#.utf8)
    let providers = try JSONDecoder().decode([JSONValue].self, from: data)
    #expect(onlineMediaProviders(providers).map { $0["id"].text } == ["applemusic", "public"])
    let playlist: JSONValue = .object(["id":.string("playlist"),"name":.string("Featured"),"cover_url":.string("/api/v1/artwork/fixture")])
    let summary = catalogSummary(playlist)
    #expect(summary.title == "Featured")
    #expect(summary.cover_url == "/api/v1/artwork/fixture")
}

@MainActor private final class EventPlaybackRuntime: RuntimeTransport {
    var paths = [String]()
    var requests = [JSONValue]()
    var snapshot: Zone
    var playlistPages: [Int: [Track]] = [:]
    var playlistTotal = 0
    var queueReply: Zone?
    init(_ snapshot: Zone) { self.snapshot = snapshot }
    func call(_ operation: String, _ body: JSONValue) async throws -> JSONValue {
        let path = body["path"].text
        paths.append(path)
        requests.append(body)
        if path.hasPrefix("/playlists/paged/tracks?") {
            let offset = URLComponents(string: path)?.queryItems?.first { $0.name == "offset" }?.value.flatMap(Int.init) ?? 0
            return .object(["items": try .encoded(playlistPages[offset] ?? []), "total": .number(Double(playlistTotal))])
        }
        if path == "/zones" { return .object(["items": .array([try .encoded(snapshot)])]) }
        if path.hasSuffix("/queue?view=state"), let queueReply { return try .encoded(queueReply) }
        return .null
    }
    func shutdown() async {}
}

@Test @MainActor func playlistRowStartsTheWholeSortedQueueAcrossPageBoundaries() async throws {
    let zone = Zone(id: "test", name: "Test", endpoint_id: "browser-local", status: "paused",
        track: nil, position: 0, volume: 0, muted: true, queue_index: 0, queue: [])
    let runtime = EventPlaybackRuntime(zone)
    runtime.playlistTotal = 205
    for offset in [0, 100, 200] {
        runtime.playlistPages[offset] = (offset..<min(offset + 100, 205)).filter { $0 != 4 }.map { row in
            Track(id: [41, 108].contains(row) ? "duplicate" : "song-\(row)", title: "Song \(row)", artist: "",
                album: "", duration: 120, format: "flac", sample_rate: 44100, bit_depth: 16)
        }
    }
    let store = MusicStore(runtime: runtime)
    store.connected = true
    store.selectedZoneID = zone.id
    store.zones = [zone]
    await store.playPlaylist("paged", sort: "title", starting: "duplicate", pageOffset: 100, row: 8)
    let requests = runtime.requests.filter { $0["path"].text.hasPrefix("/playlists/paged/tracks?") }
    #expect(requests.count == 3 && requests.allSatisfy { $0["path"].text.contains("sort=title") })
    let queue = try #require(runtime.requests.first { $0["path"].text == "/zones/test/queue?view=state" }?["json"])
    #expect(queue["track_ids"].array.count == 204)
    #expect(queue["queue_index"].integer == 107)
    #expect(queue["track_ids"].array.last?.text == "song-204")
    #expect(runtime.requests.first { $0["path"].text == "/zones/test/play" }?["json"]["queue_index"].integer == 107)
    await store.shutdown()
}

@Test @MainActor func queueReplacementThatAlreadyStartedDoesNotRequestASecondPlay() async {
    let track = Track(id: "fixture-song", title: "Song", artist: "Artist", album: "Album",
        duration: 120, format: "alac", sample_rate: 44100, bit_depth: 16)
    let zone = Zone(id: "test", name: "Test", endpoint_id: "local", status: "playing",
        track: track, position: 0, volume: 0, muted: true, playback_id: "accepted", queue_index: 0, queue: [track])
    let runtime = EventPlaybackRuntime(zone)
    runtime.queueReply = zone
    let store = MusicStore(runtime: runtime)
    store.connected = true
    store.selectedZoneID = zone.id
    store.zones = [zone]
    await store.playList([track], starting: track.id)
    #expect(runtime.paths.filter { $0 == "/zones/test/queue?view=state" }.count == 1)
    #expect(!runtime.paths.contains("/zones/test/play"))
    #expect(store.error == nil)
    await store.shutdown()
}

@Test @MainActor func onlineArtistRadioStartsOnePlaybackWithThePlatformQueue() async throws {
    let track = Track(id: "applemusic:123", title: "Song", artist: "Artist", album: "Album",
        duration: 120, format: "alac", sample_rate: 44100, bit_depth: 16, source: "applemusic")
    let zone = Zone(id: "test", name: "Test", endpoint_id: "browser-local", status: "paused",
        track: nil, position: 0, volume: 0, muted: true, queue_index: 0, queue: [])
    let runtime = EventPlaybackRuntime(zone)
    let store = MusicStore(runtime: runtime)
    store.connected = true
    store.selectedZoneID = zone.id
    store.zones = [zone]
    await store.playList([track], onlineRadio: "applemusic")
    let queues = runtime.requests.filter { $0["path"].text == "/zones/test/queue?view=state" }
    #expect(queues.count == 1)
    #expect(queues.first?["json"]["online_radio"].text == "applemusic")
    #expect(queues.first?["json"]["track_ids"].array.map(\.text) == ["applemusic:123"])
    #expect(queues.first?["json"]["queue_index"] == .null)
    #expect(runtime.paths.filter { $0 == "/zones/test/play" }.count == 1)
    await store.shutdown()
}

@Test @MainActor func playbackEventRefreshesSelectedZoneWithoutWaitingForEndpointPolling() async throws {
    let playing = Zone(id:"test",name:"Test",endpoint_id:"browser-local",status:"playing",track:nil,position:12,volume:0.5,muted:false,queue_index:0,queue:[])
    var paused = playing
    paused.status = "paused"
    paused.muted = true
    let runtime = EventPlaybackRuntime(paused)
    let store = MusicStore(runtime: runtime)
    store.connected = true
    store.selectedZoneID = playing.id
    store.zones = [playing]
    store.handleCoreEvent(.object(["type":.string("zones_changed")]))
    for _ in 0..<60 {
        if store.zone?.status == "paused" { break }
        try await Task.sleep(for: .milliseconds(10))
    }
    #expect(store.zone?.status == "paused")
    #expect(store.zone?.muted == true)
    #expect(runtime.paths == ["/zones"])
    store.stopPolling()
}

@MainActor private final class PagedPlaybackRuntime: RuntimeTransport {
    var paths: [String] = []
    var changes = false
    func call(_ operation: String, _ body: JSONValue) async throws -> JSONValue {
        let path = body["path"].text
        paths.append(path)
        let query = URLComponents(string:path)?.queryItems ?? []
        let offset = Int(query.first { $0.name == "offset" }?.value ?? "0") ?? 0
        let count = min(200, 205-offset)
        return .object(["total":.number(changes && offset>0 ? 204:205),"items":.array((offset..<offset+count).map { i in .object(["id":.string("track-\(i)"),"title":.string("Song"),"artist":.string("Artist"),"album":.string("Album"),"duration":.number(5),"format":.string("flac"),"sample_rate":.number(44100),"bit_depth":.number(16)]) })])
    }
    func shutdown() async {}
}
@Test @MainActor func playAllReadsTheWholeFilteredDirectoryAndRejectsChangingPages() async throws {
    let runtime=PagedPlaybackRuntime(), store=MusicStore(runtime: PagedPlaybackRuntime())
    let own=MusicStore(runtime:runtime)
    let ids=try await collectLibraryPlaybackIDs("/library/tracks?album_id=release&sort=release_new&offset=50&limit=50",store:own)
    #expect(ids.count == 205 && ids.last == "track-204")
    #expect(runtime.paths.count == 2)
    #expect(runtime.paths.allSatisfy { $0.contains("album_id=release") && $0.contains("sort=release_new") })
    runtime.changes=true
    await #expect(throws: RuntimeFailure.self) { try await collectLibraryPlaybackIDs("/library/tracks",store:own) }
    #expect(store.tracks.isEmpty)
}

@Test @MainActor func catalogSelectionResolvesAllPagesOncePerSongInDisplayOrder() async throws {
    let runtime = PagedPlaybackRuntime()
    let store = MusicStore(runtime: runtime)
    let paths = ["z", "a"].map { "/library/tracks?artist_id=\($0)&storage=owned" }
    let tracks = try await selectedCatalogTracks(paths, store: store)
    #expect(tracks.map(\.id) == (0..<205).map { "track-\($0)" })
    #expect(runtime.paths.count == 4)
    #expect(runtime.paths.first?.contains("artist_id=z") == true)
    #expect(runtime.paths.last?.contains("artist_id=a") == true)
    #expect(runtime.paths.allSatisfy { $0.contains("storage=owned") })
    runtime.changes = true
    await #expect(throws: RuntimeFailure.self) { try await selectedCatalogTracks(paths, store: store) }
}

@Test @MainActor func batchNextSendsOneOrderedInsertAndDoesNotReplaceTheQueue() async throws {
    let songs = ["a", "c", "b"].map { id in
        Track(id: id, title: id, artist: "Artist", album: "Album",
              duration: 90, format: "flac", sample_rate: 44100, bit_depth: 16)
    }
    let zone = Zone(id: "test", name: "Test", endpoint_id: "local", status: "playing",
        track: songs[0], position: 40, volume: 0, muted: true, playback_id: "ongoing", queue_index: 0, queue: [songs[0]])
    let runtime = EventPlaybackRuntime(zone)
    let store = MusicStore(runtime: runtime)
    store.connected = true
    store.selectedZoneID = zone.id
    store.zones = [zone]
    try await store.appendTracks(Array(songs.dropFirst()), next: true)
    let requests = runtime.requests.filter { $0["path"].text == "/zones/test/queue?view=state" }
    #expect(requests.count == 1)
    #expect(requests.first?["method"].text == "POST")
    #expect(requests.first?["json"]["play_next"] == .bool(true))
    #expect(requests.first?["json"]["track_ids"].array.map(\.text) == ["c", "b"])
    #expect(!runtime.paths.contains("/zones/test/play"))
    await store.shutdown()
}
