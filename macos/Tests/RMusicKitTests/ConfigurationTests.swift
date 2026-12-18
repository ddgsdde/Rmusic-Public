import Foundation
import Testing
@testable import RMusicKit

@Test func configurationPatchKeepsAPITypesAndExcludesReadOnlyResources() throws {
    var draft = ConfigurationDraft(values: [
        "managed_memory_bytes": .number(64 * 1_048_576), "background_concurrency": .number(2),
        "playback_cache_mode": .string("full"), "cache_eviction_mode": .string("manual_only"),
        "cache_enabled": .bool(true), "resources": .object(["used_bytes": .number(99)]),
        "cache_forced_off": .bool(true), "provider_request_limits": .object(["search_ms": .number(150), "resolve_ms": .number(100)])
    ])
    draft.set("provider_request_limits.search_ms", .number(500))
    let fields = CoreConfiguration.resources.filter { ["cache_eviction_mode", "managed_memory_bytes", "background_concurrency"].contains($0.key) }
    let result = try draft.payload(fields)
    #expect(result.object.count == 3)
    #expect(result["cache_eviction_mode"].string == "manual_only")
    #expect(CoreConfiguration.resources.allSatisfy { !["playback_cache_mode", "playback_start_mode", "cache_enabled"].contains($0.key) })
    #expect(!result.object.keys.contains("cache_enabled"))
    #expect(result["managed_memory_bytes"].number == 67_108_864)
    #expect(result["resources"].object.isEmpty)
    #expect(draft.get("provider_request_limits.resolve_ms").number == 100)
    #expect(draft.get("provider_request_limits.search_ms").number == 500)
}
@Test func invalidSettingsCannotReachCore() throws {
    var draft = ConfigurationDraft(values: ["background_concurrency": .number(1.5)])
    let concurrency = CoreConfiguration.resources.filter { $0.key == "background_concurrency" }
    #expect(throws: RuntimeFailure.self) { try draft.payload(concurrency) }
    draft.set("background_concurrency", .number(17))
    #expect(throws: RuntimeFailure.self) { try draft.payload(concurrency) }
    draft.set("catalog_scrape_enabled", .string("false"))
    #expect(throws: RuntimeFailure.self) { try draft.payload([CoreConfiguration.catalogScrape[0]]) }
    draft.set("cache_eviction_mode", .string("disabled"))
    #expect(throws: RuntimeFailure.self) { try draft.payload(CoreConfiguration.resources.filter { $0.key == "cache_eviction_mode" }) }
    draft.set("stream_quality", .string("lossless"))
    #expect(CoreConfiguration.general.allSatisfy { $0.key != "stream_quality" })
    #expect(try draft.payload(CoreConfiguration.general.filter { $0.key == "stream_quality" }) == .object([:]))
}

@Test func providerPlaybackPolicyUsesCurrentCoreOptions() {
    let supported = [JSONValue.string("download_first"), .string("stream_manual")]
    let initial = ProviderPlaybackSettings(.object(["policy": .string("download_first"), "options": .array(supported)]))
    #expect(initial.payload("download_first") == nil)
    #expect(initial.payload("stream_all") == nil)
    #expect(initial.payload("stream_manual") == .object(["policy": .string("stream_manual")]))
    let changed = ProviderPlaybackSettings(.object(["policy": .string("stream_manual"), "options": .array(supported)]))
    #expect(changed.payload("download_first") == .object(["policy": .string("download_first")]))
}

@Test func coreLyricSettingsUsePublicCapabilitiesAndEncodeOriginalAsNull() {
    let descriptors = [
        JSONValue.object(["id": .string("public"), "name": .string("公开歌词"), "enabled": .bool(false),
                          "capabilities": .array([.string("lyric_lookup_v1")])]),
        .object(["id": .string("playback"), "capabilities": .array([.string("lyrics")])]),
    ]
    #expect(CoreLyricSource.options(descriptors) == [.init(id: "public", name: "公开歌词")])
    #expect(CoreLyricSource.payload("") == .object(["default_lyric_source": .null]))
    #expect(CoreLyricSource.payload("public") == .object(["default_lyric_source": .string("public")]))
}

@MainActor private final class LyricSettingsRuntime: RuntimeTransport {
    var source = "local"
    var requests = 0
    func call(_ operation: String, _ body: JSONValue) async throws -> JSONValue {
        guard body["path"].text == "/library/tracks/track/lyrics" else { return .null }
        requests += 1
        return .object(["format": .string("plain"), "text": .string(" lyric "), "source": .string(source)])
    }
    func shutdown() async {}
}

@Test @MainActor func coreLyricSettingReloadsCurrentTrackWithoutChangingPlayback() async throws {
    let runtime = LyricSettingsRuntime(), store = MusicStore(runtime: runtime)
    let track = Track(id: "track", title: "Song", artist: "Artist", album: "Album",
                      duration: 120, format: "flac", sample_rate: 44100, bit_depth: 16)
    store.connected = true
    store.zones = [.init(id: "zone", name: "Output", endpoint_id: "output", status: "paused",
                         track: track, position: 18, volume: 1, muted: true, playback_id: "playing",
                         queue_index: 0, queue: [track])]
    store.selectedZoneID = "zone"
    func waitForLyrics(_ source: String) async throws {
        let deadline = ContinuousClock.now + .seconds(2)
        while store.details.document["source"].text != source, ContinuousClock.now < deadline { await Task.yield() }
        try #require(store.details.document["source"].text == source)
    }
    store.details.update(track, store: store)
    try await waitForLyrics("local")
    runtime.source = "public"
    store.applyLyricDefault(.string("public"))
    store.applyLyricDefault(.string("public"))
    try await waitForLyrics("public")
    #expect(runtime.requests == 2)
    #expect(store.zone?.playback_id == "playing")
    #expect(store.zone?.position == 18)
    #expect(store.lyricSettingsRevision == 1)
}

@MainActor private final class DelayedPageRuntime: RuntimeTransport {
    var pending: [CheckedContinuation<JSONValue, Never>] = []
    func call(_ operation: String, _ body: JSONValue) async throws -> JSONValue {
        if body["path"].text == "/slow" { return await withCheckedContinuation { pending.append($0) } }
        return .object(["page": body["path"]])
    }
    func release() { pending.removeFirst().resume(returning: .object(["page": .string("/slow")])) }
    func shutdown() async {}
}
@Test @MainActor func obsoleteFeatureResponseCannotOverwriteNewPageOrSession() async throws {
    let runtime = DelayedPageRuntime(), store = MusicStore(runtime: runtime), resource = ResourceStore()
    func waitForRequest() async throws {
        let deadline = ContinuousClock.now + .seconds(3)
        while runtime.pending.isEmpty, ContinuousClock.now < deadline { await Task.yield() }
        try #require(runtime.pending.count == 1)
    }
    store.connected = true
    let older = Task { await resource.load("/slow", store: store) }
    try await waitForRequest()
    #expect(await resource.load("/new", store: store))
    runtime.release()
    #expect(!(await older.value))
    #expect(resource.value["page"].text == "/new")
    let oldSession = Task { await resource.load("/slow", store: store) }
    try await waitForRequest()
    await store.disconnect()
    runtime.release()
    #expect(!(await oldSession.value))
    #expect(await resource.load("/next-session", store: store))
    #expect(resource.value["page"].text == "/next-session")
}
