import SwiftUI

struct SettingsWorkspace: View {
    let store: MusicStore
    let client: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @StoredState private var tab: String?
    @StoredState private var logs = false
    @Environment(\.colorScheme) private var scheme

    init(store: MusicStore, initialTab: String? = nil) {
        self.store = store
        client = initialTab?.hasPrefix("client-") == true
        _tab = StoredState(initialValue: initialTab)
    }

    private var clientCategories: [SettingsCategory] {
        SettingsCategory.client.map { SettingsCategory(id: "client-" + $0.id, title: $0.title, symbol: $0.symbol) }
    }
    private var coreCategories: [SettingsCategory] {
        if !store.connected { return [] }
        switch store.user["role"].text {
        case "admin": return SettingsCategory.core
        case "external": return SettingsCategory.core.filter { $0.id == "account" }
        default: return SettingsCategory.core.filter { $0.id == "account" }
        }
    }
    private var categories: [SettingsCategory] { client ? clientCategories : coreCategories }
    private var selected: SettingsCategory? { categories.first { $0.id == tab } ?? categories.first }
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(client ? "客户端设置" : "Core 设置").font(.system(size: 30, weight: .bold)).accessibilityAddTraits(.isHeader)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(categories) { item in
                        let active = selected?.id == item.id
                        Button { tab = item.id } label: {
                            Label(item.title, systemImage: item.symbol)
                                .font(.system(size: 13, weight: active ? .semibold : .regular))
                                .padding(.horizontal, 13).frame(height: 34)
                                .foregroundStyle(active ? MusicStyle.onAccent : .primary)
                                .background(active ? MusicStyle.accent : MusicStyle.panel(scheme), in: Capsule())
                        }.buttonStyle(.plain).accessibilityAddTraits(active ? .isSelected : [])
                    }
                }
            }.fixedSize(horizontal: false, vertical: true)
            Divider()
            ScrollView {
                if let selected {
                    VStack(alignment: .leading, spacing: 20) {
                        settingsContent(selected.id)
                    }.frame(maxWidth: 1080, alignment: .leading)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.bottom, 24)
                }
            }.id(selected?.id).transition(.opacity.combined(with: reduceMotion ? .identity : .offset(y: 10)))
        }.padding(.horizontal, 28).padding(.top, 24)
        .animation(reduceMotion ? nil : .smooth(duration: 0.25), value: tab)
    }

    @ViewBuilder
    private func settingsContent(_ tab: String) -> some View {
        if tab.hasPrefix("client-") {
            ClientSettingsView(store: store, tab: String(tab.dropFirst(7)))
        } else if !store.connected {
            Text("请先连接 Core。").foregroundStyle(.secondary)
        } else if tab == "account" {
            AccountSettingsView(store: store)
            if store.user["role"].text == "admin" {
                RemoteAccessSettingsView(store: store)
                DisclosureGroup("Core 名称") {
                    ConfigurationForm(store: store, title: "Core 标识", readPath: "/settings", savePath: "/settings",
                                      fields: CoreConfiguration.general.filter { $0.key == "name" })
                }
            }
        } else if store.user["role"].text != "admin" {
            Text("修改 Core 设置需要管理员权限。").foregroundStyle(.secondary)
        } else if tab == "library" {
            LibraryMaintenanceView(store: store)
            LibraryCurateView(store: store)
            CoreLyricSourceView(store: store, descriptors: store.providerDescriptors, pluginsLoaded: true)
            ConfigurationForm(store: store, title: "自动补齐资料", readPath: "/settings", savePath: "/settings",
                              fields: CoreConfiguration.general.filter { $0.key == "metadata_enabled" } + CoreConfiguration.catalogScrape)
            MetadataPriorityView(store: store, scope: .artistProfile)
            MetadataPriorityView(store: store)
            LibraryMergeSuggestionsView(store: store)
            ArtworkMaintenanceView(store: store)
        } else if tab == "backups" {
            Picker("系统与恢复", selection: $logs) {
                Text("恢复与健康").tag(false)
                Text("任务与日志").tag(true)
            }.pickerStyle(.segmented)
            if logs { BackgroundJobsView(store: store) }
            else { BackupSettingsView(store: store) }
        } else if tab == "platforms" {
            MusicPlatformsView(store: store)
            DisclosureGroup("插件扩展与高级请求设置") {
                PluginToolsView(store: store)
                ConfigurationForm(store: store, title: "音源请求限制", readPath: "/settings", savePath: "/settings", fields: CoreConfiguration.requests)
            }
        } else if tab == "resources" {
            resourceForm
            CoreResourcesView(store: store)
            CacheRepairView(store: store)
            CoreStorageView(store: store)
        }
    }
    private var resourceForm: some View {
        ConfigurationForm(store: store, title: "缓存与资源", subtitle: "Core 持久保存完整音频。起播和自动缓存方式在「音源与插件」的各插件卡片中设置。", readPath: "/settings", savePath: "/settings", fields: CoreConfiguration.resources)
    }
}
private struct CoreResourcesView: View {
    let store: MusicStore
    @StoredState private var resource = ResourceStore()
    @StoredState private var refreshID = UUID()
    var body: some View {
        FeatureCard {
            FeatureHeader(title: "资源使用", loading: resource.loading) { refreshID = UUID() }
            ResourceNotice(resource: resource)
            let data = resource.value["resources"]
            Fact(name: "受控使用", value: "\(bytes(data["used_bytes"])) / \(bytes(data["budget_bytes"]))")
            Fact(name: "播放预留", value: bytes(data["playback_reserved_bytes"]))
            Fact(name: "Core 进程", value: bytes(data["process_rss_bytes"]))
            Fact(name: "运行任务", value: String(data["active_tasks"].integer))
        }.task(id: "\(store.sessionID):\(refreshID)") { await refresh() }
    }
    private func bytes(_ value: JSONValue) -> String { if case .null = value { return "未报告" }; if value.number == 0 { return "0 B" }; return ByteCountFormatter.string(fromByteCount: Int64(max(0, min(value.number, Double(Int64.max) / 2))), countStyle: .memory) }
    private func refresh() async { await resource.load("/settings", store: store) }
}
