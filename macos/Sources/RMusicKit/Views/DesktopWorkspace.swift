import SwiftUI

struct DesktopWorkspaceRail: View {
    let store: MusicStore
    @Binding var section: String
    var collapsed: Bool = false
    let create: () -> Void
    let rename: (Playlist) -> Void
    let delete: (Playlist) -> Void
    @Environment(\.colorScheme) private var scheme

    private var theme: MusicTheme { AppearanceStore.shared.theme }
    private var colors: EditorialPalette { theme.palette(scheme) }

    var body: some View {
        VStack(alignment: collapsed ? .center : .leading, spacing: 0) {
            BrandMark(compact: collapsed)
                .padding(.horizontal, collapsed ? 12 : 20)
                .padding(.top, 30)
                .padding(.bottom, 26)
            ScrollView {
                VStack(alignment: collapsed ? .center : .leading, spacing: 4) {
                    if !store.bridgeOnly {
                        if !collapsed { group("聆听空间") }
                        item("home", "首页", "house")
                        item("browse", "曲库", "books.vertical", selected: section == "library" || section == "daily-playlist")
                        item("discover", "在线媒体", "globe")
                        item("playlists", "歌单与收藏", "music.note.list", selected: section == "downloads")
                        item("favorites", "我喜欢的", "heart")
                    }
                    if !collapsed { group("声学与核心").padding(.top, 19) }
                    else { Divider().padding(.vertical, 10).padding(.horizontal, 12) }
                    item("outputs", "播放设备", "hifispeaker")
                    item("dsp", "DSP 声学", "slider.horizontal.3")
                    item("stats", "聆听统计", "chart.bar.xaxis")
                    item("settings", "Core 设置", "gearshape")
                    item("client-settings", "客户端设置", "macwindow")
                    if !store.bridgeOnly && !collapsed {
                        HStack {
                            group("我的歌单")
                            Spacer()
                            Button("新建歌单", systemImage: "plus", action: create).labelStyle(.iconOnly)
                                .buttonStyle(.plain).help("新建歌单")
                        }.padding(.top, 18).padding(.trailing, 10)
                        ForEach(store.collection.playlists.prefix(8)) { list in
                            item("playlist:" + list.id, list.name, "music.note")
                                .contextMenu {
                                    Button("重命名") { rename(list) }
                                    Button("删除", role: .destructive) { delete(list) }
                                }
                        }
                    }
                }.padding(.horizontal, collapsed ? 8 : 12)
            }.scrollIndicators(.hidden)
            CoreSidebarCard(store: store, active: section == "connection", compact: collapsed) {
                section = "connection"
            }
            .padding(.horizontal, collapsed ? 8 : 14)
            .padding(.top, 10)
            .padding(.bottom, 16)
        }
        .frame(width: collapsed ? 68 : 212)
        .background(theme.rail(scheme))
        .accessibilityIdentifier("desktopSidebar")
    }

    private func group(_ name: String) -> some View {
        Text(name).font(.caption2.weight(.medium)).tracking(1.5)
            .foregroundStyle(EditorialPalette.color(colors.muted))
            .padding(.leading, 11).padding(.bottom, 5)
    }
    private func item(_ id: String, _ title: String, _ symbol: String, selected: Bool = false) -> some View {
        let current = selected || section == id
        return Button {
            section = id
        } label: {
            Group {
                if collapsed {
                    Image(systemName: symbol)
                        .font(.system(size: 15, weight: current ? .semibold : .regular))
                        .frame(width: 40, height: 36)
                } else {
                    Label(title, systemImage: symbol)
                        .font(.system(size: 13, weight: current ? .semibold : .regular))
                        .lineLimit(1)
                        .padding(.horizontal, 12).frame(height: 36)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .foregroundStyle(current ? MusicStyle.accent : EditorialPalette.color(colors.muted))
            .background(alignment: .leading) {
                if current {
                    RoundedRectangle(cornerRadius: 11).fill(MusicStyle.accent.opacity(0.12))
                }
            }
            .contentShape(Rectangle())
        }.buttonStyle(.plain)
            .help(title)
            .accessibilityLabel(title)
            .accessibilityAddTraits(current ? .isSelected : [])
            .accessibilityIdentifier("desktopSection-\(id)")
    }
}

struct DesktopWorkspaceHeader: View {
    @Bindable var store: MusicStore
    @Binding var section: String
    @Binding var sidebarCollapsed: Bool
    @State private var showSignal = false
    @Environment(\.colorScheme) private var scheme

    @State private var searchFocused = false

    var body: some View {
        HStack(spacing: 12) {
            Button {
                withAnimation(.easeInOut(duration: 0.2)) { sidebarCollapsed.toggle() }
            } label: {
                Image(systemName: "sidebar.left")
                    .font(.system(size: 14, weight: .medium))
                    .frame(width: 30, height: 30)
                    .background(MusicStyle.elevated(scheme), in: RoundedRectangle(cornerRadius: 8))
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(MusicStyle.cardBorder(scheme)))
            }
            .buttonStyle(.plain)
            .help(sidebarCollapsed ? "展开左侧栏" : "收起左侧栏")

            HStack(spacing: 9) {
                Image(systemName: "magnifyingglass").font(.system(size: 13)).foregroundStyle(.secondary)
                WorkspaceSearchField(text: $store.query, placeholder: "搜索歌曲、专辑、艺术家", fontSize: 13, focused: $searchFocused)
                    .frame(height: 22)
            }
            .padding(.horizontal, 12).padding(.vertical, 6)
            .frame(minWidth: 110, maxWidth: 360)
            .background(MusicStyle.elevated(scheme), in: Capsule())
            .overlay(Capsule().strokeBorder(searchFocused ? MusicStyle.accent.opacity(0.55) : MusicStyle.cardBorder(scheme)))
            Spacer(minLength: 4)
            if store.connected {
                PlaybackTransferButton(store: store)
                Menu {
                    ForEach(store.onlinePlaybackZones) { zone in
                        Button {
                            store.selectPlaybackZone(zone.id)
                        } label: {
                            Label(store.playbackOutputLabel(zone),
                                  systemImage: store.selectedZoneID == zone.id ? "checkmark.circle.fill" : "hifispeaker")
                        }.disabled(store.systemSleeping)
                    }
                    Divider()
                    Button("管理播放设备") { section = "outputs" }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "hifispeaker").font(.caption)
                        Text(store.zone.map { store.playbackOutputLabel($0) } ?? "播放设备").lineLimit(1)
                        Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold)).foregroundStyle(.secondary)
                    }
                    .font(.callout).padding(.horizontal, 11).padding(.vertical, 6)
                    .background(MusicStyle.elevated(scheme), in: Capsule())
                    .overlay(Capsule().strokeBorder(MusicStyle.cardBorder(scheme)))
                    .frame(minWidth: 80, maxWidth: 210)
                }.menuStyle(.borderlessButton)
                    .accessibilityLabel("选择播放设备")
                Button("信号路径", systemImage: "waveform.path") { showSignal.toggle() }
                    .labelStyle(.iconOnly).buttonStyle(MusicControlStyle())
                    .popover(isPresented: $showSignal) { SignalPathView(store: store, close: { showSignal = false }, compact: true).frame(width: 366) }
            }
            ThemeMenu()
            if !store.bridgeOnly && store.connected {
                AccountMenuButton(store: store, section: $section)
            } else {
                Button("本机设置", systemImage: "gearshape") { section = "client-settings" }
                    .labelStyle(.iconOnly).buttonStyle(MusicControlStyle())
            }
        }
        .padding(.horizontal, 26).frame(height: 68)
        .background(MusicStyle.canvas(scheme))
        .overlay(alignment: .bottom) {
            Rectangle().fill(EditorialPalette.color(AppearanceStore.shared.theme.palette(scheme).border)).frame(height: 1)
        }
    }
}
