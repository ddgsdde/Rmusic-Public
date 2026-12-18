import Foundation
import Testing
@testable import RMusicKit

private func json(_ text: String) throws -> JSONValue { try JSONDecoder().decode(JSONValue.self, from: Data(text.utf8)) }
@Test func cloudPlaylistCoverDoesNotDependOnImportedTrackIDs() throws {
    let value = try json(#"{"id":"cloud-list","source":"qqmusic","name":"Cloud","cover_url":"https://y.gtimg.cn/cover.jpg","track_count":842}"#)
    let entry = PlaylistEntry(value: value, cloud: true)
    #expect(entry.artwork?.cover_url == "https://y.gtimg.cn/cover.jpg")
    #expect(entry.artwork?.id.hasPrefix("playlist:") == true)
    #expect(PlaylistEntry(value: try json(#"{"id":"empty","cover_url":null}"#), cloud: true).artwork == nil)
}
@Test @MainActor func outputLabelsFollowHostAndOutputRenamesAndReleaseOldInventory() throws {
    let labels = OutputLabels()
    let zone = try json(#"{"id":"z","name":"Old zone","endpoint_id":"e","status":"paused","position":0,"volume":1,"muted":false,"queue_index":0,"queue":[]}"#).decode(Zone.self)
    labels.accept([try json(#"{"name":"Living room Mac","outputs":[{"id":"e","name":"USB DAC"}]}"#)])
    #expect(labels.label(zone) == "Living room Mac · USB DAC")
    labels.accept([try json(#"{"name":"Desk Mac","outputs":[{"id":"e","name":"Headphones"}]}"#)])
    #expect(labels.label(zone) == "Desk Mac · Headphones")
    labels.reset(); #expect(labels.label(zone) == "Old zone")
}
@Test @MainActor func signalTimelineRejectsOldTracksAndPlaybackInstances() throws {
    let zone = try json(#"{"id":"z","name":"BlackHole","endpoint_id":"e","status":"playing","track":{"id":"current","title":"Test","artist":"Artist","album":"Album","duration":30,"format":"flac","sample_rate":96000,"bit_depth":24},"position":1,"volume":1,"muted":false,"playback_id":"instance","queue_index":0,"queue":[]}"#).decode(Zone.self)
    let current = try json(#"{"name":"BlackHole","playback":{"track_id":"current","core_playback_id":"instance","signal_path":{"sample_rate":96000,"bit_depth":24,"channels":2,"exclusive":false,"processing":["CoreAudio PCM decode"]}}}"#)
    #expect(SignalPresentation(zone: zone, endpoint: current, info: .null).hasReport)
    #expect(SignalPresentation.outputLabel(zone: zone, endpoint: current, measured: 192000) == "192 kHz")
    #expect(SignalPresentation.outputLabel(zone: zone, endpoint: current, measured: nil) == "96 kHz")
    let old = try json(#"{"playback":{"track_id":"old","core_playback_id":"instance","signal_path":{"sample_rate":48000}}}"#)
    #expect(!SignalPresentation(zone: zone, endpoint: old, info: .null).hasReport)
    let stale = try json(#"{"playback":{"track_id":"current","core_playback_id":"previous","signal_path":{"sample_rate":48000}}}"#)
    #expect(!SignalPresentation(zone: zone, endpoint: stale, info: .null).hasReport)
    #expect(SignalPresentation.outputLabel(zone: zone, endpoint: stale, measured: nil) == "音源 96 kHz")
    let wrongInfo = try json(#"{"track_id":"old","format":"mp3","verified":true,"sample_rate":44100,"bit_depth":16}"#)
    let clock = PlaybackPresentationClock()
    clock.accept(try json(#"{"playback_id":"instance","track_id":"current","local":true,"position":1,"output_sample_rate":44100}"#), zone: zone, roundTrip: 0)
    #expect(clock.outputRate(for: zone) == 44100)
    clock.accept(try json(#"{"playback_id":"instance","track_id":"old","local":true,"position":1,"output_sample_rate":48000}"#), zone: zone, roundTrip: 0)
    #expect(clock.outputRate(for: zone) == 44100)
    clock.reset()
    #expect(clock.outputRate(for: zone) == nil)
    let presentation = SignalPresentation(zone: zone, endpoint: current, info: wrongInfo)
    #expect(presentation.stages[0].detail.contains("96"))
    #expect(presentation.stages[0].status != "已校验")
    #expect(presentation.stages.last?.status == "系统混音")
    #expect(presentation.rating == "强化")
    #expect(SignalPresentation(zone: zone, endpoint: stale, info: .null).rating == "待确认")
    let exact = try json(#"{"playback":{"track_id":"current","core_playback_id":"instance","signal_path":{"exclusive":true,"bit_perfect_eligible":true,"sample_rate":96000,"bit_depth":24}}}"#)
    let original = SignalPresentation(zone:zone, endpoint:exact, info:.null)
    #expect(original.rating == "无损")
    #expect(original.integrity.contains("软件链"))
    let lossy = try json(#"{"track_id":"current","format":"mp3","sample_rate":44100}"#)
    #expect(SignalPresentation(zone:zone, endpoint:exact, info:lossy).rating == "有损")
}
@Test @MainActor func cloudDirectoryDoesNotHideDifferentAccountsOrCollectedLists() throws {
    let local = try json(#"[{"id":"local","sync":{"provider":"qqmusic","playlist_id":"same","account_context":"a"}}]"#).array
    let cloud = try json(#"[{"id":"same","source":"qqmusic","account_context":"a"},{"id":"same","source":"qqmusic","account_context":"b"},{"id":"collected","source":"qqmusic","account_context":"a","kind":"collected"}]"#).array
    let all = PlaylistCatalog.entries(local: local, cloud: cloud, source: "all")
    #expect(all.count == 3)
    #expect(all.filter(\.cloud).count == 2)
    #expect(all.contains { $0.value["id"].text == "collected" })
    #expect(PlaylistCatalog.entries(local: local, cloud: cloud, source: "local").count == 1)
    #expect(PlaylistCatalog.entries(local: local, cloud: cloud, source: "other").isEmpty)
}
@Test func cloudPagingContinuesAndRejectsInvalidCursors() throws {
    #expect(try ProviderPagination(page: 1, response: json(#"{"next_page":2}"#)).next == 2)
    #expect(try ProviderPagination(page: 2, response: json(#"{"next_page":null}"#)).next == nil)
    #expect(throws: RuntimeFailure.self) { try ProviderPagination(page: 1, response: json(#"{"next_page":1}"#)) }
    #expect(throws: RuntimeFailure.self) { try ProviderPagination(page: 1, response: json(#"{"next_page":2.5}"#)) }
}
@Test func firstListeningHistoryRequestOmitsInvalidEmptyCursor() {
    #expect(!statsHistoryPath(cursor: "").contains("cursor="))
    #expect(!statsHistoryPath(cursor: nil).contains("cursor="))
    #expect(statsHistoryPath(cursor: "100:session").contains("cursor="))
}

@MainActor private final class PagedProviderRuntime: RuntimeTransport {
    var invalidTotal = false
    var providerPages: [JSONValue] = []
    var writes: [JSONValue] = []
    var paths: [String] = []
    func call(_ operation: String, _ body: JSONValue) async throws -> JSONValue {
        let path = body["path"].text; paths.append(path)
        if path.hasPrefix("/sync/starts?") { return .object(["items": .array([])]) }
        if path.hasPrefix("/zones/") {
            writes.append(body)
            return .object(["status": .string("playing"), "playback_id": .string("accepted"),
                            "queue_index": body["json"]["queue_index"]])
        }
        if path == "/playlists" || path == "/playlist-directory" || path == "/plugins" { return .object(["items": .array([])]) }
        let page = URLComponents(string: path)?.queryItems?.first { $0.name == "page" }?.value.flatMap(Int.init) ?? 1
        if !providerPages.isEmpty {
            guard providerPages.indices.contains(page - 1) else { throw RuntimeFailure(message: "Fixture page unavailable") }
            return providerPages[page - 1]
        }
        let first = (page - 1) * 100, last = min(page * 100, 205)
        return .object(["playlist_id": .string("long"), "total": .number(invalidTotal && page == 2 ? 204 : 205), "next_page": page < 3 ? .number(Double(page + 1)) : .null,
                        "items": .array((first..<last).map { .object(["id": .string("example:\($0)")]) })])
    }
    func shutdown() async {}
}
private func applePlaylistPage(_ ids: [String], total: Int, next: Int?, totalKnown: Bool? = nil) -> JSONValue {
    var fields: [String: JSONValue] = ["playlist_id": .string("pl.fixture"), "total": .number(Double(total)),
        "next_page": next.map { .number(Double($0)) } ?? .null,
        "items": .array(ids.map { .object(["id": .string($0)]) })]
    if let totalKnown { fields["total_known"] = .bool(totalKnown) }
    return .object(fields)
}
@Test @MainActor func providerPlaylistPlaysTheDisplayedMixEvenWhenCoreRefreshesIt() async throws {
    let runtime = PagedProviderRuntime()
    let store = MusicStore(runtime: runtime)
    let resource = ResourceStore()
    let shown = (1...25).map { "applemusic:shown-\($0)" }
    runtime.providerPages = [applePlaylistPage(shown, total: 25, next: nil)]
    let path = "/providers/applemusic/playlists/pl%2Efixture/tracks?collection=all&page=1"
    await resource.load(path, store: store)
    #expect(resource.value["items"].array.map { $0["id"].text } == shown)
    runtime.providerPages = [applePlaylistPage(["applemusic:another"], total: 1, next: nil)]
    var displayed = DisplayedPlaylistPages()
    displayed.record(resource.value, page: 1)
    let ids = try await collectProviderPlaylistIDs("applemusic", playlist: "pl.fixture", store: store, displayed: displayed) { _, _ in }
    #expect(ids.map(\.text) == shown)
    #expect(runtime.paths == [path])
    store.selectedZoneID = "test"
    store.zones = [.init(id: "test", name: "Mac", endpoint_id: "output", status: "playing",
                         position: 0, volume: 0, muted: true, queue_index: 0, queue: [])]
    let request = ProviderPlaylistRequest(provider: "applemusic", playlist: "pl.fixture", session: store.sessionID,
                                          zoneID: "test", displayed: displayed, page: 1)
    try await request.submit(to: store, current: { true }) { _, _ in }
    #expect(runtime.writes.count == 1)
    let write = try #require(runtime.writes.first)
    #expect(write["method"].text == "PUT")
    #expect(write["path"].text == "/zones/test/queue?view=state")
    #expect(write["json"]["track_ids"].array.map(\.text) == shown)
    #expect(write["json"]["queue_index"] == .number(0))
    #expect(write["json"]["shuffle"] == .bool(false))
}

@Test @MainActor func providerPlaylistFetchesOnlyUnseenPagesAndKeepsDuplicateOccurrences() async throws {
    let runtime = PagedProviderRuntime()
    let store = MusicStore(runtime: runtime)
    store.selectedZoneID = "test"
    store.zones = [.init(id: "test", name: "Mac", endpoint_id: "output", status: "playing",
                         position: 0, volume: 0, muted: true, queue_index: 0, queue: [])]
    let first = applePlaylistPage(["a", "b"], total: 5, next: 2, totalKnown: true)
    let second = applePlaylistPage(["c", "a"], total: 5, next: 3)
    runtime.providerPages = [.null, .null, applePlaylistPage(["d"], total: 5, next: nil)]
    var pages = DisplayedPlaylistPages()
    pages.record(first, page: 1)
    pages.record(second, page: 2)
    var request = ProviderPlaylistRequest(provider: "applemusic", playlist: "pl.fixture", session: store.sessionID,
        zoneID: "test", displayed: pages, page: 2, selection: (1, "a"))
    try await request.submit(to: store, current: { true }) { _, _ in }
    #expect(runtime.paths.filter { $0.hasPrefix("/providers/") } == ["/providers/applemusic/playlists/pl%2Efixture/tracks?page=3"])
    let write = try #require(runtime.writes.first)
    #expect(write["json"]["track_ids"].array.map(\.text) == ["a", "b", "c", "a", "d"])
    #expect(write["json"]["queue_index"] == .number(3))
    request.append = true
    request.selection = nil
    try await request.submit(to: store, current: { true }) { _, _ in }
    #expect(runtime.writes.count == 2)
    #expect(runtime.writes.last?["method"].text == "POST")
    #expect(runtime.writes.last?["json"]["track_ids"] == write["json"]["track_ids"])
}

@Test @MainActor func providerPlaylistRejectsChangedTargetOrIncompletePagesBeforeQueueWrite() async throws {
    let runtime = PagedProviderRuntime()
    let store = MusicStore(runtime: runtime)
    store.selectedZoneID = "test"
    store.zones = [.init(id: "test", name: "Mac", endpoint_id: "output", status: "playing",
                         position: 0, volume: 0, muted: true, queue_index: 0, queue: [])]
    var pages = DisplayedPlaylistPages()
    pages.record(applePlaylistPage(["a"], total: 2, next: 2, totalKnown: true), page: 1)
    let request = ProviderPlaylistRequest(provider: "applemusic", playlist: "pl.fixture", session: store.sessionID,
        zoneID: "test", displayed: pages, page: 1)
    runtime.providerPages = [.null, applePlaylistPage([], total: 2, next: nil)]
    await #expect(throws: RuntimeFailure.self) {
        try await request.submit(to: store, current: { true }) { _, _ in }
    }
    runtime.providerPages[1] = applePlaylistPage(["b"], total: 2, next: nil)
    var stillOpen = true
    await #expect(throws: CancellationError.self) {
        try await request.submit(to: store, current: { stillOpen }) { _, _ in stillOpen = false }
    }
    store.selectedZoneID = "other"
    await #expect(throws: CancellationError.self) {
        try await request.submit(to: store, current: { true }) { _, _ in }
    }
    #expect(runtime.writes.isEmpty)
}

@Test @MainActor func applePlaylistAcceptsItsLegacyPageCountsAndKeepsTheSelectedOccurrence() async throws {
    let runtime = PagedProviderRuntime()
    let store = MusicStore(runtime: runtime)
    let first = (1...25).map { "applemusic:\($0)" }
    let second = ["applemusic:25"] + (27...30).map { "applemusic:\($0)" }
    runtime.providerPages = [applePlaylistPage(first, total: 25, next: 2), applePlaylistPage(second, total: 30, next: nil)]
    var secondOffset: Int?
    var progressTotals: [Int?] = []
    let ids = try await collectProviderPlaylistIDs("applemusic", playlist: "pl.fixture", store: store, visit: { page, offset, _ in
        if page == 2 { secondOffset = offset }
    }) { _, total in progressTotals.append(total) }
    #expect(ids.map(\.text) == first + second)
    #expect(secondOffset == 25)
    #expect(progressTotals == [nil, 30])
    #expect(runtime.paths.count == 2)
}
@Test @MainActor func applePlaylistFollowsExplicitContinuationAcrossFilteredPages() async throws {
    let runtime = PagedProviderRuntime()
    let store = MusicStore(runtime: runtime)
    let first = applePlaylistPage(["applemusic:1"], total: 1, next: 2, totalKnown: false)
    let empty = applePlaylistPage([], total: 25, next: 3, totalKnown: false)
    let last = applePlaylistPage(["applemusic:2"], total: 51, next: nil, totalKnown: false)
    runtime.providerPages = [first, empty, last]
    let ids = try await collectProviderPlaylistIDs("applemusic", playlist: "pl.fixture", store: store) { _, _ in }
    #expect(ids.map(\.text) == ["applemusic:1", "applemusic:2"])

    runtime.providerPages = [first, try json(#"{"playlist_id":"pl.fixture","total":25,"items":[],"total_known":false}"#)]
    await #expect(throws: RuntimeFailure.self) {
        try await collectProviderPlaylistIDs("applemusic", playlist: "pl.fixture", store: store) { _, _ in }
    }
}
@Test @MainActor func pluginPageCountsAreNotPlaylistTotals() async throws {
    let runtime = PagedProviderRuntime()
    let store = MusicStore(runtime: runtime)
    let first = (1...25).map { "plugin:\($0)" }
    runtime.providerPages = [applePlaylistPage(first, total:25, next:2),
        applePlaylistPage([], total:25, next:3),
        applePlaylistPage(["plugin:25"], total:51, next:nil)]
    let ids = try await collectProviderPlaylistIDs("plugin",playlist:"pl.fixture",store:store) { _,_ in }
    #expect(ids.map(\.text) == first + ["plugin:25"])
}
@Test @MainActor func entireCloudPlaylistUsesAllPagesAndNeverCommitsPartialResults() async throws {
    let runtime = PagedProviderRuntime()
    let actual = MusicStore(runtime: runtime)
    let ids = try await collectProviderPlaylistIDs("example", playlist: "long", store: actual) { _, _ in }
    #expect(ids.count == 205)
    #expect(ids.last?.text == "example:204")
    #expect(runtime.paths.count == 3)
    runtime.paths = []; runtime.invalidTotal = true
    await #expect(throws: RuntimeFailure.self) { try await collectProviderPlaylistIDs("example", playlist: "long", store: actual) { _, _ in } }
    #expect(runtime.paths.count == 2)
    #expect(runtime.paths.allSatisfy { !$0.contains("/queue") })
}
@Test @MainActor func playlistCatalogDoesNotRetainItsWindowStore() async {
    let runtime = PagedProviderRuntime()
    var window: MusicStore? = MusicStore(runtime: runtime)
    weak let released = window
    let catalog = PlaylistCatalog()
    await catalog.load(window!)
    window = nil
    #expect(released == nil)
}

@Test @MainActor func remoteVolumeUsesExplicitConfigurationAndNeverAnotherEndpointsReport() throws {
    let store = MusicStore(runtime: PagedProviderRuntime())
    let zone = try json(#"{"id":"zone","name":"Remote","endpoint_id":"remote","status":"paused","track":null,"position":0,"volume":0.3,"muted":false,"queue_index":0,"queue":[]}"#).decode(Zone.self)
    store.zones = [zone]; store.selectedZoneID = zone.id
    #expect(store.volumeMode == .fixed)
    store.signalEndpoint = try json(#"{"id":"remote","output_config":{"volume_control":"software"}}"#)
    #expect(store.volumeMode == .software)
    #expect(store.volumeValue == 0.3)
    store.signalEndpoint = try json(#"{"id":"another","output_config":{"volume_control":"software"}}"#)
    #expect(store.volumeMode == .fixed)
}

@Test func coreConversionIsShownOnlyFromThisPlaybackReport() throws {
    let zone = try json(#"{"id":"z","name":"BlackHole","endpoint_id":"e","status":"playing","track":{"id":"current","title":"Test","artist":"Artist","album":"Album","duration":30,"format":"flac","sample_rate":96000,"bit_depth":24},"position":1,"volume":1,"muted":false,"playback_id":"instance","queue_index":0,"queue":[]}"#).decode(Zone.self)
    let endpoint = try json(#"{"playback":{"track_id":"current","core_playback_id":"instance","signal_path":{"sample_rate":48000,"bit_depth":24,"channels":2,"exclusive":false,"processing":["Core PCM conversion: 48000 Hz / 24 bit / 2 ch","HAL driver: float 32 bit"]}}}"#)
    let presentation = SignalPresentation(zone: zone, endpoint: endpoint, info: .null)
    #expect(presentation.stages.first { $0.name == "传输" }?.status == "Core 转换")
    #expect(!presentation.stages.contains { $0.name == "DSP" || $0.name == "淡入淡出" })
    #expect(presentation.stages.last?.detail.contains("48") == true)
}

@Test func signalPathShowsOnlyEffectiveSettingsAndReportsLoudnessByProcessor() throws {
    var zone = try json(#"{"id":"z","name":"USB","endpoint_id":"e","status":"playing","track":{"id":"t","title":"Test","artist":"","album":"","duration":30,"format":"flac","sample_rate":48000,"bit_depth":24},"position":1,"volume":1,"muted":false,"playback_id":"p","queue_index":0,"queue":[],"dsp":{"enabled":true,"normalize":true,"target_lufs":-14,"preamp_db":0,"bands":[]},"transitions":{"fade_in_ms":80,"fade_out_ms":120}}"#).decode(Zone.self)
    func report(_ stages: [String]) -> SignalPresentation {
        let signal: JSONValue = .object(["sample_rate": .number(48000), "bit_depth": .number(24),
            "channels": .number(2), "processing": .array(stages.map(JSONValue.string))])
        return SignalPresentation(zone: zone, endpoint: .object(["playback": .object(["track_id": .string("t"),
            "core_playback_id": .string("p"), "signal_path": signal])]), info: .null)
    }
    let core = report(["Core DSP · 按音区设置处理", "Normalization pending measured LUFS"])
    #expect(!core.stages.contains { ["DSP", "参数均衡", "增益与余量"].contains($0.name) })
    #expect(core.stages.first { $0.name == "响度均衡" }?.status == "待分析")
    #expect(core.stages.first { $0.name == "淡入淡出" }?.detail.hasPrefix("Core") == true)
    #expect(report(["Core DSP · 按音区设置处理", "Core loudness applied"]).stages.first { $0.name == "响度均衡" }?.status == "已应用")
    zone.track?.integrated_lufs = -19
    zone.id = "travel-e"
    let travel = report(["Shared DSP f64", "Shared fade envelope"])
    #expect(travel.stages.first { $0.name == "响度均衡" }?.detail.hasPrefix("播放设备") == true)
    #expect(travel.stages.first { $0.name == "淡入淡出" }?.status == "已应用")
}
