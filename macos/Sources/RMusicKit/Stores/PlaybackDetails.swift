import Foundation
import Observation

@MainActor @Observable
final class PlaybackDetails {
    var lines: [LyricLine] = []
    var document: JSONValue = .null
    var documentID = UUID()
    @ObservationIgnored private var upgrade: Task<Void, Never>?
    @ObservationIgnored private var rendering: Task<Void, Never>?
    var lyricError: String?
    var loading = false
    @ObservationIgnored private var trackDuration: Double = 0
    var trackID: String?
    var outputError: String?
    var recovery: PlaybackRecovery?
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var cachedDocuments: [String: (value: JSONValue, expires: ContinuousClock.Instant?)] = [:]
    @ObservationIgnored private var pendingDocuments: [String: (task: Task<JSONValue, Error>, id: UUID)] = [:]
    @ObservationIgnored private var cacheOwner: UUID?
    @ObservationIgnored private var cacheRevision = UUID()
    @ObservationIgnored private var requestID = UUID()
    @ObservationIgnored private var prefetchTask: Task<Void, Never>?
    @ObservationIgnored private var nextID: String?
    private func lyricDocument(_ track: Track, store: MusicStore, force: Bool = false) async throws -> JSONValue {
        let owner = store.sessionID
        if cacheOwner != owner { clearLyricsCache(); cacheOwner = owner }
        if let cached = cachedDocuments[track.id], cached.expires.map({ $0 > .now }) ?? true { return cached.value }
        if let pending = pendingDocuments[track.id] {
            let value = try await pending.task.value
            if pending.task.isCancelled { throw CancellationError() }
            return value
        }
        let revision = cacheRevision
        let request = UUID()
        let pending = Task { try await store.api("/library/tracks/\(track.id.pathComponentEncoded)/lyrics" + (force ? "?refresh=true" : "")) }
        pendingDocuments[track.id] = (pending, request)
        do {
            let value = try await pending.value
            guard cacheOwner == owner, store.sessionID == owner, cacheRevision == revision,
                  pendingDocuments[track.id]?.id == request else { throw CancellationError() }
            pendingDocuments.removeValue(forKey: track.id)
            cache(value, for: track.id)
            return value
        } catch {
            if pendingDocuments[track.id]?.id == request { pendingDocuments.removeValue(forKey: track.id) }
            throw error
        }
    }
    private func cache(_ value: JSONValue, for id: String) {
        let fallback = value["preferred_source"].string.map { $0 != value["source"].text } ?? false
        let empty = value["text"].text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && value["word_timing"].array.isEmpty
        cachedDocuments[id] = (value, fallback || empty ? .now.advanced(by: .seconds(60)) : nil)
        if cachedDocuments.count > 32, let old = cachedDocuments.keys.first(where: { $0 != id && $0 != trackID }) { cachedDocuments.removeValue(forKey: old) }
    }

    // A provider can finish after the initial response. Keep the reader, its
    // scroll anchor and the current frame alive while parsing the replacement.
    func lyricAvailable(_ id: String, store: MusicStore) {
        guard id == trackID else {
            cachedDocuments.removeValue(forKey: id)
            pendingDocuments.removeValue(forKey: id)?.task.cancel()
            return
        }
        upgrade?.cancel()
        let owner = store.sessionID, request = requestID, initial = task
        upgrade = Task { [weak self, weak store] in
            do {
                try await Task.sleep(for: .milliseconds(120))
                await initial?.value
                try Task.checkCancellation()
                guard let self, let store, owner == store.sessionID, request == requestID,
                      trackID == id, document["selection"]["source"].string == nil else { return }
                let value = try await store.api("/library/tracks/\(id.pathComponentEncoded)/lyrics?cached_only=true")
                try Task.checkCancellation()
                guard value != document, value["selection"]["source"].string == nil else { return }
                let language = UserDefaults.standard.string(forKey: "lyricLanguage") ?? ""
                let parsed = try await Self.parse(value, language: language, trackDuration: trackDuration)
                try Task.checkCancellation()
                guard owner == store.sessionID, request == requestID, trackID == id,
                      language == (UserDefaults.standard.string(forKey: "lyricLanguage") ?? ""),
                      !parsed.isEmpty else { return }
                func quality(_ rows: [LyricLine], _ doc: JSONValue) -> (Int, Int, Int) {
                    let timing = rows.contains { !$0.words.isEmpty } ? 3 : rows.contains { $0.time >= 0 } ? 2 : rows.isEmpty ? 0 : 1
                    let selected = doc["preferred_source"].string
                    return (timing, selected != nil && selected == doc["source"].string ? 1 : 0,
                            rows.contains { !($0.translation ?? "").isEmpty } ? 1 : 0)
                }
                guard quality(parsed, value) > quality(lines, document) else { return }
                rendering?.cancel()
                cache(value, for: id)
                document = value
                lines = parsed
                lyricError = nil
            } catch { /* A missed upgrade must never replace readable lyrics with an error. */ }
        }
    }

    func prefetch(_ zone: Zone?, store: MusicStore) {
        let next = zone.flatMap { zone -> Track? in
            guard zone.shuffle != true, zone.repeat != "one", zone.queue.indices.contains(zone.queue_index + 1) else { return nil }
            return zone.queue[zone.queue_index + 1]
        }
        guard next?.id != nextID else { return }
        prefetchTask?.cancel(); nextID = next?.id
        guard let next, let current = zone?.track else { return }
        prefetchTask = Task { [weak self, weak store] in
            guard let self, let store else { return }
            do { _ = try await lyricDocument(current, store: store); try Task.checkCancellation(); _ = try await lyricDocument(next, store: store) } catch { }
        }
    }
    private func clearLyricsCache() {
        upgrade?.cancel()
        cacheRevision = UUID()
        pendingDocuments.values.forEach { $0.task.cancel() }
        pendingDocuments = [:]
        cachedDocuments = [:]
    }
    func invalidateLyricSource(store: MusicStore) {
        prefetchTask?.cancel()
        nextID = nil
        clearLyricsCache()
        update(store.zone?.track, store: store, reload: true)
    }
    func invalidateLyricSelection(_ id: String, store: MusicStore) {
        cachedDocuments.removeValue(forKey: id)
        pendingDocuments.removeValue(forKey: id)?.task.cancel()
        if id == store.zone?.track?.id { update(store.zone?.track, store: store, reload: true) }
    }
    func reset() { prefetchTask?.cancel(); nextID = nil; clearLyricsCache(); cacheOwner = nil; requestID = UUID(); task?.cancel(); rendering?.cancel(); document = .null; documentID = UUID(); trackID = nil; lines = []; lyricError = nil; outputError = nil; recovery = nil; loading = false }
    func update(_ track: Track?, store: MusicStore, reload: Bool = false, force: Bool = false) {
        guard reload || track?.id != trackID else { return }
        upgrade?.cancel(); task?.cancel(); rendering?.cancel(); document = .null; documentID = UUID(); trackID = track?.id; lines = []; lyricError = nil
        let request = UUID()
        requestID = request
        trackDuration = track?.duration ?? 0
        guard let track else { loading = false; return }
        let epoch = store.sessionID
        task = Task { [weak self, weak store] in
            guard let self, let store else { return }
            loading = true
            defer { if requestID == request { loading = false } }
            do {
                let document = try await lyricDocument(track, store: store, force: force)
                try Task.checkCancellation()
                guard epoch == store.sessionID, trackID == track.id else { return }
                let language = UserDefaults.standard.string(forKey: "lyricLanguage") ?? ""
                let parsed = try await Self.parse(document, language: language, trackDuration: track.duration)
                try Task.checkCancellation(); guard epoch == store.sessionID, trackID == track.id else { return }
                self.document = document; documentID = UUID(); lines = parsed
            } catch is CancellationError {} catch { if epoch == store.sessionID, requestID == request { lyricError = error.localizedDescription } }
        }
    }
    func selectLanguage(_ language: String) {
        rendering?.cancel(); let document = document, owner = documentID, duration = trackDuration
        rendering = Task { [weak self] in
            do { let parsed = try await Self.parse(document, language: language, trackDuration: duration); try Task.checkCancellation(); guard owner == self?.documentID else { return }; self?.lines = parsed }
            catch is CancellationError {} catch { if owner == self?.documentID { self?.lyricError = error.localizedDescription } }
        }
    }
    nonisolated private static func parse(_ document: JSONValue, language: String, trackDuration: Double) async throws -> [LyricLine] {
        let worker = Task.detached(priority: .utility) { try Task.checkCancellation(); return try renderLyricDocument(document, language: language, trackDuration: trackDuration) }
        return try await withTaskCancellationHandler { try await worker.value } onCancel: { worker.cancel() }
    }
    func retry(_ store: MusicStore) {
        invalidateCurrent(store, force: true)
    }

    func chooseLyric(source: String?, recording: String? = nil, store: MusicStore) async throws {
        guard let track = store.zone?.track else { return }
        let session = store.sessionID
        let path = "/library/tracks/\(track.id.pathComponentEncoded)/lyrics"
        _ = try await store.api(path, method: "PUT", body: .object([
            "source": source.map(JSONValue.string) ?? .null,
            "recording": recording.map(JSONValue.string) ?? .null,
        ]))
        guard session == store.sessionID, track.id == store.zone?.track?.id else { return }
        invalidateCurrent(store)
    }

    private func invalidateCurrent(_ store: MusicStore, force: Bool = false) {
        prefetchTask?.cancel()
        nextID = nil
        clearLyricsCache()
        update(store.zone?.track, store: store, reload: true, force: force)
    }
    func active(at position: Double) -> Int? {
        // The timed document is sorted by timestamp. Use upper bound so equal
        // timestamps retain the existing last-line-wins behaviour.
        var lo = 0, hi = lines.count
        while lo < hi {
            let mid = lo + (hi - lo) / 2
            if lines[mid].time <= position { lo = mid + 1 } else { hi = mid }
        }
        guard lo > 0, lines[lo - 1].time >= 0 else { return nil }
        return lines[lo - 1].id
    }
    func refreshStatus(_ store: MusicStore) async throws {
        let epoch = store.sessionID
        let report = try await store.runtimeCall("status")
        guard epoch == store.sessionID else { return }
        let output = report["items"].array.first { $0["id"].string == store.zone?.endpoint_id }
        recovery = PlaybackRecovery.resolve(zone: store.zone, report: output?["report"] ?? .null)
        outputError = recovery?.kind == .buffering ? nil : recovery?.message
    }
}
