import SwiftUI

struct PlaybackQueuePanel: View {
    let store: MusicStore
    let close: () -> Void
    @StoredState private var order = "default"
    @StoredState private var radio = [Track]()
    @StoredState private var radioOpen = false
    @StoredState private var radioStatus = ""
    @StoredState private var applyingOrder = false
    @StoredState private var selectionAction = WorkflowAction()
    @StoredState private var selecting = false
    @StoredState private var selected: Set<Int> = []
    var body: some View {
        let queue = store.zone?.queue ?? []
        let ids = queue.map(\.id)
        let scope = "queue:\(store.sessionID):\(store.zone?.id ?? ""):\(store.zone?.playback_id ?? "")"
        let arrangedIndices = trackOrder(queue, by: order)
        VStack(alignment: .leading, spacing: 16) {
            HStack { Text("播放队列（\(store.zone?.queue.count ?? 0)）").font(.headline); Spacer(); Button("清空") { Task { await clear() } }.disabled(store.zone?.queue.isEmpty != false); Button("关闭队列", systemImage: "xmark", action: close).labelStyle(.iconOnly).buttonStyle(MusicControlStyle()) }
            ThemePicker("音区", selection: Binding(get: { store.selectedZoneID }, set: { store.selectPlaybackZone($0) })) { ForEach(store.selectablePlaybackZones) { Text(store.playbackOutputLabel($0)).tag($0.id) } }
            HStack(spacing: 8) {
                CatalogSortPicker(title: "显示排序", value: $order, options: trackSortOptions)
                if !selecting, order != "default", let original = store.zone, queue.count > 1 {
                    Button {
                        applyingOrder = true
                        Task {
                            await store.commitQueueOrder(original, order: arrangedIndices)
                            applyingOrder = false
                            order = "default"
                        }
                    } label: {
                        Text(applyingOrder ? "应用中…" : "设为播放顺序")
                            .font(.caption.weight(.medium))
                            .padding(.horizontal, 10).padding(.vertical, 6)
                            .foregroundStyle(MusicStyle.accent)
                            .background(MusicStyle.accent.opacity(0.14), in: Capsule())
                            .overlay(Capsule().strokeBorder(MusicStyle.accent.opacity(0.32)))
                    }
                    .buttonStyle(.plain)
                    .disabled(applyingOrder)
                }
                Spacer(minLength: 0)
                Button(selecting ? "退出多选" : "多选") { selecting.toggle(); selected = [] }.disabled(queue.isEmpty || applyingOrder)
            }
            if selecting, let zone = store.zone {
                HStack {
                    Text("已选 \(selected.count) 首").font(.caption.monospacedDigit())
                    Button(selected.count == queue.count ? "清空选择" : "全选") {
                        selected = selected.count == queue.count ? [] : Set(queue.indices)
                    }
                    let picked = arrangedIndices.filter(selected.contains).map { queue[$0] }
                    Menu("批量操作") {
                        Button("播放所选") {
                            Task { await store.playList(picked) }
                        }.disabled(!store.canPlay)
                        Button("移至下一首") {
                            let moved = arrangedIndices.filter { selected.contains($0) && $0 != zone.queue_index }
                            let movedSet = Set(moved)
                            let remaining = queue.indices.filter { !movedSet.contains($0) }
                            guard let current = remaining.firstIndex(of: zone.queue_index) else { return }
                            let next = Array(remaining[...current]) + moved + Array(remaining.dropFirst(current + 1))
                            applyingOrder = true
                            Task { await store.commitQueueOrder(zone, order: next); selected = []; applyingOrder = false }
                        }.disabled(selected.subtracting([zone.queue_index]).isEmpty || !store.canPlay || applyingOrder)
                        Button("加入队列末尾") { Task { await store.enqueue(picked) } }.disabled(!store.canPlay)
                        Menu("添加到歌单") {
                            let editable = store.collection.playlists.filter { $0.smart_query == nil }
                            if editable.isEmpty { Text("暂无可写入的歌单") }
                            ForEach(editable) { target in
                                Button(target.name) {
                                    selectionAction.run(store: store, operation: {
                                        try await store.collection.change(picked, playlist: target, store: store)
                                        return .null
                                    }) { _ in selectionAction.notice = "已添加到\(target.name)" }
                                }
                            }
                        }
                        Button("下载所选") {
                            selectionAction.run(store: store, operation: {
                                try await store.downloads.queue(picked.map(\.id), store: store)
                                return .null
                            }) { _ in selectionAction.notice = "已提交下载" }
                        }
                    }.disabled(picked.isEmpty || applyingOrder || selectionAction.busy || !store.connected)
                }.controlSize(.small)
                WorkflowNotice(action: selectionAction)
            }
            if let zone = store.zone {
                VStack(alignment: .leading, spacing: 6) {
                    Toggle(isOn: Binding(get: { zone.autoplay?["enabled"].boolean ?? true }, set: { enabled in
                        Task { await store.perform {
                            var config = zone.autoplay?.object ?? ["source": .string("mixed"), "fallback_local": .bool(true)]
                            config["enabled"] = .bool(enabled)
                            _ = try await store.api("/zones/\(zone.id.pathComponentEncoded)", method: "PATCH", body: .object(["autoplay": .object(config)]))
                            try await store.refreshZones()
                        }}
                    })) {
                        Label("队列电台", systemImage: "dot.radiowaves.left.and.right")
                    }.toggleStyle(.switch).controlSize(.small)
                    if zone.autoplay?["enabled"].boolean != false {
                        DisclosureGroup("续播推荐", isExpanded: $radioOpen) {
                            if let next = radio.first {
                                HStack {
                                    ArtworkView(track: next, store: store, radius: 6).frame(width: 36, height: 36)
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text(next.title).lineLimit(1)
                                        Text(next.source == "local" ? "本地 · 延续队列风格" : "云端 · 延续队列风格").font(.caption).foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button("跳过") { Task { await loadRadio(zone, skip: next.id) } }
                                }
                            } else {
                                Text(radioStatus == "waiting" || radioStatus == "unavailable" ? "暂无可播候选，电台会重试。" : radioStatus == "preparing" ? "正在准备下一批歌曲…" : "接近队列末尾时准备相似歌曲。")
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }.task(id: "\(store.sessionID):\(radioOpen):\(zone.id):\(zone.playback_id ?? ""):\(zone.autoplay?["enabled"].boolean ?? true):\(zone.queue.count):\(store.radioRevision)") {
                    if radioOpen, zone.autoplay?["enabled"].boolean != false { await loadRadio(zone) } else { radio = []; radioStatus = "" }
                }
            }
            Divider()
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 4) {
                        ForEach(arrangedIndices, id: \.self) { index in
                            let track = queue[index]
                            HStack(spacing: 2) {
                            if selecting {
                                Toggle("选择 \(track.title)", isOn: Binding(get: { selected.contains(index) }, set: { value in
                                    if value { selected.insert(index) } else { selected.remove(index) }
                                })).toggleStyle(.checkbox).labelsHidden()
                            } else if order == "default" { TrackOrderHandle(scope: scope, ids: ids, index: index) }
                            Button { Task { await store.transport("play", body: ["queue_index": .number(Double(index))]) } } label: {
                                HStack(spacing: 10) {
                                    ArtworkView(track: track, store: store, radius: 7).frame(width: 40, height: 40)
                                    VStack(alignment: .leading, spacing: 5) { Text(track.title).font(.system(size: 12, weight: .medium)).lineLimit(1); CatalogTextLink(track: track, store: store).font(.system(size: 10)).foregroundStyle(.secondary).lineLimit(1); CatalogTextLink(track: track, store: store, album: true).font(.system(size: 10)).foregroundStyle(.secondary).lineLimit(1) }
                                    Spacer(minLength: 0)
                                    if store.zone?.queue_index == index { Image(systemName: store.zone?.status == "playing" ? "waveform" : "pause.fill").foregroundStyle(MusicStyle.accent) }
                                    else { Text(timeLabel(track.duration)).font(.system(size: 9).monospacedDigit()).foregroundStyle(.secondary) }
                                }.padding(9).background(store.zone?.queue_index == index ? MusicStyle.accent.opacity(0.1) : .clear, in: RoundedRectangle(cornerRadius: 10))
                            }.buttonStyle(.plain).disabled(!store.canPlay || selecting)
                            }.contextMenu { TrackActions(track: track, store: store) }.modifier(TrackOrderDrop(scope: scope, ids: ids, index: index, enabled: order == "default" && !selecting) { from, to in
                                if let original = store.zone { Task { await store.reorderQueue(original, from: from, to: to) } }
                            }).id(index)
                        }
                    }
                    if store.zone?.queue.isEmpty != false { ContentUnavailableView("队列为空", systemImage: "music.note.list") }
                }.task(id: store.zone?.id) { if let index = store.zone?.queue_index { proxy.scrollTo(index, anchor: .center) } }
            }
        }.padding(18).onChange(of: store.sessionID) { selected = []; selecting = false; selectionAction.cancel() }
            .onChange(of: store.zone?.id) { selected = []; selecting = false }
            .onChange(of: ids) { selected = [] }
    }
    private func loadRadio(_ zone: Zone, skip: String? = nil) async {
        let owner = store.sessionID
        let path = "/zones/\(zone.id.pathComponentEncoded)/radio"
        let value = try? await store.api(path, method: skip == nil ? "GET" : "POST", body: skip.map { .object(["track_id": .string($0)]) })
        guard !Task.isCancelled, store.sessionID == owner, store.zone?.id == zone.id else { return }
        radio = (try? value?["items"].decode([Track].self)) ?? []
        radioStatus = value?["status"].text ?? ""
    }
    private func clear() async { await store.perform { guard let zone = store.zone else { return }; try await store.requireUngrouped(zone.id); _ = try await store.api("/zones/\(zone.id.pathComponentEncoded)/queue", method: "DELETE"); try await store.refreshZones() } }
}
