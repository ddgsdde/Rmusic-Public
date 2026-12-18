import SwiftUI

struct ClientSettingsView: View {
    let store: MusicStore
    let tab: String
    @StoredState private var limit = 2.0
    @AppStorage("playerLowPerformance") private var lowPerformance = false

    var body: some View {
        switch tab {
        case "appearance":
            VStack(alignment: .leading, spacing: 20) {
                AppearanceView()
                Toggle("减少播放页动画", isOn: $lowPerformance)
            }
        case "streaming":
            StreamingSettingsView(store: store)
        case "metadata":
            MetadataSettingsView(store: store)
        case "outputs":
            OutputsView(store: store)
        default:
            FeatureCard {
                Text("本机下载与播放缓存").font(.headline)
                Fact(name: "自动缓存", value: ByteCountFormatter.string(fromByteCount: Int64(clamping: store.downloads.used), countStyle: .file))
                Fact(name: "手动保留", value: ByteCountFormatter.string(fromByteCount: Int64(clamping: store.downloads.manualBytes), countStyle: .file))
                TextField("容量上限 · GiB", value: $limit, format: .number).frame(maxWidth: 360)
                Button("保存上限") {
                    Task { await store.perform { try await store.downloads.setLimit(UInt64((limit * 1024 * 1024 * 1024).rounded()), store: store) } }
                }.disabled(!store.connected || !limit.isFinite || !(0.1...1000).contains(limit))
            }.task { limit = Double(store.downloads.limit) / (1024 * 1024 * 1024) }
        }
    }
}
