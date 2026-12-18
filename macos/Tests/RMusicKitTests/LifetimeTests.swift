import Foundation
import Testing
@testable import RMusicKit

@MainActor private final class IdleRuntime: RuntimeTransport {
    func call(_ operation: String, _ body: JSONValue) async throws -> JSONValue {
        if operation == "devices" { return .array([]) }
        return .object(["items": .array([])])
    }
    func shutdown() async {}
}

@Test @MainActor func discoveryDoesNotKeepAnAbandonedWindowStoreAlive() async {
    var store: MusicStore? = MusicStore(runtime: IdleRuntime())
    weak var released = store
    await store?.prepare()
    await Task.yield()
    store = nil
    await Task.yield()
    #expect(released == nil, "Discovery polling must not own its window store during the idle interval")
    released?.discovery.stop()
}

@MainActor private final class ReconnectingRuntime: RuntimeTransport {
    var downloadReads = 0
    var endpointReads = 0
    var failingPaths: [String: Int] = [:]
    var failedDownload = false
    var statusReads = 0
    func call(_ operation: String, _ body: JSONValue) async throws -> JSONValue {
        if operation == "request", body["path"].text == "/endpoints" { endpointReads += 1 }
        if operation == "request", body["path"].text == "/status" { statusReads += 1 }
        if let status = failingPaths[body["path"].text], operation == "request" {
            throw RuntimeFailure(message: "Request timed out", status: status)
        }
        if operation == "outputs" { return .object(["host_id": .string("mac-test"), "items": .array([])]) }
        if operation == "downloads" {
            downloadReads += 1
            if failedDownload { throw RuntimeFailure(message: "Download list timed out", status: 503) }
            return .object(["items": .array([]), "jobs": .object([:]), "used_bytes": .number(0), "limit_bytes": .number(1024)])
        }
        return .object(["items": .array([])])
    }
    func shutdown() async {}
}

@Test @MainActor func steadyPlaybackPollDoesNotReloadEndpointInventory() async throws {
    let runtime = ReconnectingRuntime()
    let store = MusicStore(runtime: runtime)
    store.connected = true
    store.coreReachable = true
    store.selectedZoneID = "fixture-zone"
    try await store.pollOnce(refreshOutputs: false)
    #expect(runtime.endpointReads == 0)
    try await store.pollOnce(refreshOutputs: true)
    #expect(runtime.endpointReads == 1)
    await store.shutdown()
}

@Test @MainActor func homeTimeoutKeepsPlaybackConnectionAndClearsOnRefresh() async throws {
    let runtime = ReconnectingRuntime()
    let store = MusicStore(runtime: runtime)
    let home = ResourceStore()
    store.connected = true
    store.coreReachable = true
    #expect(await home.load("/library/home", store: store))
    let previous = home.value

    runtime.failingPaths["/library/home"] = 504
    #expect(await !home.load("/library/home", store: store))
    #expect(home.status == 504 && home.canRetry)
    #expect(home.value == previous)
    #expect(store.coreReachable)
    #expect(store.connectionIssue == nil)
    #expect(store.error == nil)

    runtime.failingPaths = [:]
    #expect(await home.load("/library/home", store: store))
    #expect(home.error == nil)
    await store.shutdown()
}

@Test func recentPlaybackUsesHistoryOrderAndDeduplicatesTracks() {
    let items: [JSONValue] = [
        .object(["track_id": .string("newest"), "title": .string("Newest listen"), "cover_url": .string("/cover/newest")]),
        .object(["track_id": .string("newest"), "title": .string("Older listen")]),
        .object(["session_id": .string("unplayable")])
    ] + (1...15).map { .object(["track_id": .string("track-\($0)"), "title": .string("Track \($0)")]) }
    let tracks = recentListeningTracks(.object(["items": .array(items)]))
    #expect(tracks.map(\.id) == ["newest"] + (1...11).map { "track-\($0)" })
    #expect(tracks.first?.title == "Newest listen")
    #expect(tracks.first?.cover_url == "/cover/newest")
}

@Test @MainActor func playbackPollingRecoversWhileDownloadListFails() async throws {
    let runtime = ReconnectingRuntime()
    let store = MusicStore(runtime: runtime)
    store.connected = true
    runtime.failingPaths["/zones"] = 503
    do {
        try await store.pollOnce(refreshOutputs: false)
        Issue.record("Expected the playback request to fail")
    } catch { await store.handle(error) }
    #expect(!store.coreReachable && store.connectionIssue != nil)

    runtime.failingPaths = [:]
    runtime.failedDownload = true
    try await store.pollOnce(refreshOutputs: false)
    let deadline = ContinuousClock.now + .seconds(1)
    while runtime.downloadReads == 0, ContinuousClock.now < deadline { await Task.yield() }
    #expect(runtime.downloadReads == 1)
    try await store.pollOnce(refreshOutputs: false)
    #expect(store.coreReachable && store.connectionIssue == nil && store.error == nil)
    await store.shutdown()
}

@Test @MainActor func unavailableCoreKeepsSessionAndRecoversWithoutHistoricalConnectionError() async throws {
    let store = MusicStore(runtime: ReconnectingRuntime())
    store.connected = true; store.coreReachable = true
    store.selectedZoneID = "preserved-zone"
    await store.handle(RuntimeFailure(message: "Connection refused", status: 503))
    #expect(store.connected)
    #expect(!store.coreReachable)
    #expect(!store.canPlay)
    #expect(store.selectedZoneID == "preserved-zone")
    #expect(store.connectionIssue != nil)
    try await store.pollOnce()
    #expect(store.coreReachable)
    #expect(store.connectionIssue == nil)
    #expect(store.error == nil)
    await store.handle(RuntimeFailure(message: "Expired session", status: 401))
    #expect(!store.connected)
    #expect(!store.coreReachable)
}

@Test @MainActor func slowPlaybackPollChecksCoreHealthBeforeReportingDisconnection() async throws {
    let runtime = ReconnectingRuntime()
    let store = MusicStore(runtime: runtime)
    store.connected = true
    store.coreReachable = true
    store.onlineEndpoints = ["fixture-output"]
    store.selectedZoneID = "fixture-zone"
    runtime.failingPaths["/zones"] = 408
    do { try await store.pollOnce(refreshOutputs: false) }
    catch { await store.handlePollingFailure(error) }
    #expect(runtime.statusReads == 1)
    #expect(store.coreReachable && store.connectionIssue == nil && store.error == nil)
    #expect(store.onlineEndpoints == ["fixture-output"])

    runtime.failingPaths["/status"] = 503
    do { try await store.pollOnce(refreshOutputs: false) }
    catch { await store.handlePollingFailure(error) }
    #expect(runtime.statusReads == 2)
    #expect(store.connected && !store.coreReachable && store.connectionIssue != nil)
    #expect(store.selectedZoneID == "fixture-zone")
    await store.shutdown()
}

@Test @MainActor func downloadStartingCommandsUseCoreDeadline() {
    let actions = [("PUT", "queue?view=state"), ("POST", "queue"), ("POST", "play"),
                   ("POST", "next"), ("POST", "previous"), ("POST", "ended")]
    for (method, path) in actions {
        #expect(RuntimeClient.deadline(for: "request", body: .object([
            "method": .string(method), "path": .string("/zones/fixture/" + path)
        ])) == nil)
    }
    #expect(RuntimeClient.deadline(for: "request", body: .object([
        "method": .string("GET"), "path": .string("/zones/fixture/queue")
    ])) == 60)
}

@Test @MainActor func idleDownloadPollingSkipsResortingUntilExplicitRefreshOrActiveJob() async throws {
    let runtime = ReconnectingRuntime()
    let store = MusicStore(runtime: runtime)
    store.connected = true
    for _ in 0..<12 { try await store.downloads.refreshDuringPlaybackPoll(store) }
    #expect(runtime.downloadReads == 1)
    try await store.downloads.refresh(store)
    #expect(runtime.downloadReads == 2)
    store.downloads.jobs["fixture"] = DownloadJob(state: "downloading", error: nil, received: 1, total: 2)
    try await store.downloads.refreshDuringPlaybackPoll(store)
    #expect(runtime.downloadReads == 3)
}
