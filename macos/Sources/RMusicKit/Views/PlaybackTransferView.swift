import SwiftUI

struct PlaybackTransferButton: View {
    let store: MusicStore
    @StoredState private var open = false
    var body: some View {
        Button("播放流转", systemImage: "arrow.left.arrow.right") { open = true }
            .labelStyle(.iconOnly).buttonStyle(MusicControlStyle()).help("将完整播放队列流转到另一个设备")
            .disabled(!store.connected || !store.onlinePlaybackZones.contains(where:{!$0.id.hasPrefix("travel-") && (!$0.queue.isEmpty || $0.preparing != nil)}))
            .popover(isPresented: $open) { PlaybackTransferView(store: store) }
    }
}
private struct PlaybackTransferView: View {
    let store: MusicStore
    @Environment(\.dismiss) private var dismiss
    @StoredState private var sourceID = ""
    @StoredState private var targetID = ""
    @StoredState private var busy = false
    @StoredState private var error: String?
    private var transferable: [Zone] { store.onlinePlaybackZones.filter { !$0.id.hasPrefix("travel-") } }
    private var sources: [Zone] { transferable.filter { !$0.queue.isEmpty || $0.preparing != nil } }
    private var source: Zone? { sources.first { $0.id == sourceID } }
    private var targets: [Zone] { transferable.filter { $0.endpoint_id != source?.endpoint_id } }
    private var target: Zone? { targets.first { $0.id == targetID } }
    private var preparing: Bool { source?.preparing != nil || target?.preparing != nil }
    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            HStack { Text("播放流转").font(.title2.bold()); Spacer(); Button("关闭") { dismiss() }.disabled(busy) }
            Text("完整队列、播放顺序、循环／随机设置及当前位置一起流转，保留播放或暂停状态。目标准备好后原设备停止，目标使用自己的音量与输出设置。").font(.callout).foregroundStyle(.secondary)
            Picker("来源设备", selection: $sourceID) {
                Text("选择来源").tag("")
                ForEach(sources) { zone in Text(store.outputLabels.label(zone)).tag(zone.id) }
            }.disabled(busy)
            Picker("目标设备", selection: $targetID) {
                Text("选择目标").tag("")
                ForEach(targets) { zone in Text(store.outputLabels.label(zone)).tag(zone.id) }
            }.disabled(busy)
            if let source { Text("\(source.queue.count) 首 · \(source.track?.title ?? "播放队列") · \(timeLabel(source.position))").font(.caption).foregroundStyle(.secondary) }
            if let target, !target.queue.isEmpty, !busy { Text("将替换目标现有的 \(target.queue.count) 首队列。").font(.caption).foregroundStyle(.secondary) }
            ForEach([source, target].compactMap { $0 }) { zone in
                if let download = zone.preparing {
                    Text("\(store.outputLabels.label(zone)) · \(download.title) · \(download.label)").font(.caption).foregroundStyle(.secondary)
                }
            }
            if let error, !preparing { Text(error).font(.callout).foregroundStyle(.orange).textSelection(.enabled) }
            HStack { if busy { ProgressView().controlSize(.small) }; Spacer(); Button(busy ? "正在准备目标设备…" : error == nil ? "流转到此设备" : "重试流转") { transfer() }.buttonStyle(.borderedProminent).disabled(busy || source?.track == nil || target == nil || preparing) }
        }.padding(28).frame(width: 420).onAppear { sourceID = sources.first(where:{$0.id==store.selectedZoneID})?.id ?? sources.first?.id ?? "" }
            .onChange(of: sourceID) { targetID = ""; error = nil }
            .onChange(of: targetID) { error = nil }
            .onChange(of: targets.map(\.id)) { if !busy && !targets.contains(where: { $0.id == targetID }) { targetID = "" } }
            .interactiveDismissDisabled(busy)
    }
    private func transfer() {
        guard let source, let target else { return }; busy = true; error = nil
        let epoch = store.sessionID
        Task {
            defer { busy = false }
            do {
                let result = try await store.api("/zones/\(source.id.pathComponentEncoded)/transfer", method: "POST", body: .object(["target_zone_id": .string(target.id), "expected_playback_id": source.playback_id.map(JSONValue.string) ?? .null]))
                guard epoch == store.sessionID else { return }
                for key in ["source", "target"] {
                    if let moved = try? result[key].decode(Zone.self), let index = store.zones.firstIndex(where: { $0.id == moved.id }) {
                        store.zones[index] = moved
                    }
                }
                store.selectPlaybackZone(target.id)
                dismiss()
            } catch {
                if (error as? RuntimeFailure)?.status == 409 { _ = try? await store.refreshZoneState() }
                if epoch == store.sessionID { self.error = error.localizedDescription }
            }
        }
    }
}
