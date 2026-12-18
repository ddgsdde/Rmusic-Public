import SwiftUI

/// Selection is scoped to the displayed page; only explicit selection exposes batch download.
struct SelectableTrackList: View {
    let tracks: [Track]
    let store: MusicStore
    var startIndex = 0
    var playlist: Playlist?
    var showCatalogDetails = false
    var serverSorted = false
    var recommendationScores: [String: JSONValue] = [:]
    var playbackTracks: [Track]? = nil
    var playRow: ((Track, Int) -> Void)? = nil
    var storage: JSONValue = .null
    var cacheOne: ((Track) -> Void)? = nil
    @StoredState private var order = "default"
    private var displayedTracks: [Track] { sortedTracks(tracks, by: order) }
    @StoredState private var selecting = false
    @StoredState private var selected: Set<String> = []
    @StoredState private var sorting = false
    @StoredState private var batchAction = WorkflowAction()
    private var available: Set<String> { Set(tracks.filter { $0.available != false }.map(\.id)) }
    private var picked: [Track] {
        var seen = Set<String>()
        return displayedTracks.filter { selected.contains($0.id) && seen.insert($0.id).inserted }
    }
    var body: some View {
        VStack(spacing: 12) {
            HStack(spacing: 12) {
                if selecting {
                    Text("已选 \(selected.count) 首").font(.caption).foregroundStyle(.secondary)
                    Button(selected == available ? "清空选择" : "全选本页") { selected = selected == available ? [] : available }
                    Button("播放所选") { let tracks = picked; Task { await store.playList(tracks) } }
                        .disabled(selected.isEmpty || !store.canPlay)
                    Menu("批量操作") {
                        Button("下一首播放") { let tracks = picked; Task { await store.enqueue(tracks, next: true) } }.disabled(!store.canPlay)
                        Button("加入队列") { let tracks = picked; Task { await store.enqueue(tracks) } }.disabled(!store.canPlay)
                        Button("下载所选") {
                            let ids = picked.map(\.id)
                            batchAction.run(store: store, operation: { try await store.downloads.queue(ids, store: store); return .null }) { _ in
                                batchAction.notice = "已提交 \(ids.count) 首下载"
                            }
                        }
                        Menu("添加到歌单") {
                            ForEach(store.collection.playlists.filter { $0.smart_query == nil && $0.id != playlist?.id }) { target in
                                Button(target.name) { changePlaylist(target) }
                            }
                        }
                        if let playlist, playlist.smart_query == nil {
                            Button(playlist.id == store.collection.favoriteID ? "取消喜欢" : "移出歌单") { changePlaylist(playlist, remove: true) }
                        }
                    }.disabled(selected.isEmpty || batchAction.busy || !store.connected)
                    Spacer()
                    Button("完成") { selecting = false; selected = [] }
                } else {
                    if !serverSorted { CatalogSortPicker(title: "本页排序", value: $order, options: trackSortOptions) }
                    Spacer()
                    if !recommendationScores.isEmpty { Text("偏好分").font(.caption).foregroundStyle(.secondary) }
                    Button("多选", systemImage: "checklist") { selecting = true }.disabled(tracks.isEmpty)
                }
            }.controlSize(.small)
            WorkflowNotice(action: batchAction)
            LazyVStack(spacing: 2) {
                ForEach(Array(displayedTracks.enumerated()), id: \.offset) { index, track in
                    HStack(spacing: 6) {
                        if let playlist, playlist.smart_query == nil, reorderable(playlist) {
                            TrackOrderHandle(scope: "playlist:\(store.sessionID):\(playlist.id)", ids: playlist.track_ids, index: startIndex + index).disabled(sorting || selecting)
                        }
                        if selecting {
                            Toggle("选择 \(track.title)", isOn: Binding(get: { selected.contains(track.id) }, set: { wanted in
                                if wanted { selected.insert(track.id) } else { selected.remove(track.id) }
                            })).labelsHidden().toggleStyle(.checkbox).disabled(track.available == false)
                        }
                        MusicTrackRow(track: track, index: startIndex + index, store: store, play: {
                            if let playRow { playRow(track, index) }
                            else { Task { await store.playList(playbackTracks ?? displayedTracks, starting: track.id) } }
                        }, playlist: playlist, showCatalogDetails: showCatalogDetails).disabled(selecting)
                        if let state = storage[track.id].string {
                            Text(["local":"已在本地曲库", "cache":"已缓存", "online":"仅在线"][state] ?? state).font(.caption).foregroundStyle(.secondary)
                            if let cacheOne, state == "online", !selecting {
                                Button("缓存入库", systemImage: "arrow.down.to.line") { cacheOne(track) }.labelStyle(.iconOnly).help("缓存入库")
                            }
                        }
                        if !recommendationScores.isEmpty {
                            let score = recommendationScores[track.id].map { $0.number.formatted(.number.precision(.fractionLength(0...1))) }
                            Text(score ?? "–").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                                .frame(width: 52, alignment: .trailing).padding(.trailing, 8)
                                .accessibilityLabel(score.map { "偏好分 \($0)" } ?? "暂无偏好分")
                        }
                    }.background(selecting && selected.contains(track.id) ? MusicStyle.accent.opacity(0.10) : .clear, in: RoundedRectangle(cornerRadius: 8))
                        .modifier(TrackOrderDrop(scope: "playlist:\(store.sessionID):\(playlist?.id ?? "")", ids: playlist?.track_ids ?? [], index: startIndex + index, enabled: !sorting && !selecting && playlist.map(reorderable) == true) { from, to in
                        if let playlist { move(playlist, from: from, to: to) }
                    })
                }
            }
        }.onChange(of: tracks.map(\.id)) { selected = selected.intersection(available) }
            .onChange(of: store.sessionID) { selected = []; selecting = false }
            .onDisappear { batchAction.cancel() }
    }
    private func changePlaylist(_ playlist: Playlist, remove: Bool = false) {
        let tracks = picked
        batchAction.run(store: store, operation: {
            try await store.collection.change(tracks, playlist: playlist, remove: remove, store: store)
            return .null
        }) { _ in batchAction.notice = remove ? "已从歌单移出 \(tracks.count) 首" : "已添加 \(tracks.count) 首到歌单" }
    }
    private func reorderable(_ playlist: Playlist) -> Bool {
        playlist.id != store.collection.favoriteID && order == "default" && (!serverSorted || store.collection.sort == "default") && playlist.smart_query == nil && Array(playlist.track_ids.dropFirst(startIndex).prefix(tracks.count)) == tracks.map { track in playlist.track_ids.contains(track.id) ? track.id : (track.provider_data ?? .null)["cached_from"]["track_id"].string ?? track.id }
    }
    private func move(_ playlist: Playlist, from: Int, to: Int) {
        sorting = true
        Task {
            await store.perform {
                let epoch = store.sessionID
                let reordered = movedTrackIDs(playlist.track_ids, from: from, to: to)
                _ = try await store.api("/playlists/\(playlist.id.pathComponentEncoded)", method: "PUT", body: .object([
                    "track_ids": .array(reordered.map(JSONValue.string)),
                    "expected": .object(["name": .string(playlist.name), "track_ids": .array(playlist.track_ids.map(JSONValue.string))]),
                ]))
                guard epoch == store.sessionID else { return }
                if store.collection.selectedID == playlist.id && store.collection.page * 100 == startIndex {
                    let visible = Dictionary(tracks.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
                    let next = reordered.dropFirst(startIndex).prefix(tracks.count).compactMap { visible[$0] }
                    if next.count == tracks.count { withAnimation(.easeInOut(duration: 0.18)) { store.collection.tracks = next } }
                }
                try await store.collection.refresh(store)
            }
            sorting = false
        }
    }
}
