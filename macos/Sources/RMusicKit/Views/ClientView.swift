import SwiftUI
import AppKit

/// Navigation, workspace and optional queue or signal panel share one window.
public struct ClientView: View {
    @Bindable var store: MusicStore
    @StoredState private var themeMenu = ThemeMenuPresentation()
    @StoredState private var section = "connection"
    @StoredState private var dailyPlaylist: DailyPlaylistSnapshot?
    @StoredState private var dailyOrigin = "home"
    @StoredState private var settingsOnLogin = false
    @Namespace private var artworkMotion
    @StoredState private var player = false
    @State private var windowState = ListeningWindowState(visible: true, appActive: true)
    @StoredState private var queue = false
    @StoredState private var editing = false
    @StoredState private var playlistName = ""
    @StoredState private var renaming: Playlist?
    @StoredState private var deleting: Playlist?
    @StoredState private var dspZone: String?
    @StoredState private var desktopSidebarCollapsed = false
    @Environment(\.colorScheme) private var inheritedScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private var scheme: ColorScheme { AppearanceStore.shared.scheme ?? inheritedScheme }
    public init(store: MusicStore) {
        self.store = store
        _section = StoredState(initialValue: store.bridgeOnly ? "outputs" : "home")
    }
    public var body: some View {
        ZStack {
            if store.workspaceReady {
                workspace
                    .allowsHitTesting(store.workspaceReady)
                    .transition(.opacity.combined(with: reduceMotion ? .identity : .scale(scale: 0.985)).combined(with: reduceMotion ? .identity : .offset(y: 12)))
            } else if settingsOnLogin {
                VStack(alignment: .leading, spacing: 0) {
                    Button("返回 Core 登录", systemImage: "chevron.left") { settingsOnLogin = false }
                        .padding(20)
                    NavigationStack { SettingsWorkspace(store: store, initialTab: "client-appearance") }
                }.background(MusicStyle.canvas(scheme))
            } else {
                NavigationStack { LoginScreen(store: store, coreUnavailable: store.startupUnavailable) }
                    .allowsHitTesting(!store.workspaceReady)
                    .transition(.opacity.combined(with: reduceMotion ? .identity : .scale(scale: 1.015)))
            }
        }
        .animation(reduceMotion ? .easeInOut(duration: 0.12) : .smooth(duration: 0.55), value: store.workspaceReady)
        .overlay(alignment: .bottomTrailing) {
            if store.workspaceReady, let notice = store.notice {
                HStack(spacing: 10) {
                    Text(notice).font(.caption).lineLimit(2)
                    Button("关闭提示", systemImage: "xmark") { store.notice = nil }.labelStyle(.iconOnly).buttonStyle(MusicControlStyle())
                }.padding(12).frame(maxWidth: 360).background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12)).padding(.trailing, 24).padding(.bottom, store.connected && !store.bridgeOnly ? 108 : 24)
            }
        }
        .overlay(alignment: .topTrailing) {
            if store.workspaceReady { SimilarSongsNotice(store: store).padding(.top, 42).padding(.trailing, 16) }
        }
        .onChange(of: store.sessionID) {
            store.similarSongs.close()
            store.dismissCatalog()
            dailyPlaylist = nil
            if section == "daily-playlist" { section = dailyOrigin }
        }
        .task(id: store.notice) {
            guard let notice = store.notice else { return }
            do { try await Task.sleep(for: .seconds(4)) } catch { return }
            if store.notice == notice { store.notice = nil }
        }
        .overlayPreferenceValue(ThemeMenuAnchor.self) { anchor in ThemeMenuOverlay(presentation: themeMenu, anchor: anchor) }
        .environment(themeMenu)
        .toolbar(removing: .title)
        .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
        .background { ListeningWindowMonitor { windowState = $0 } }
        .onChange(of: windowState.needsUpdates(player: player), initial: true) { _, needed in
            store.setUIActive(needed)
        }
        .onChange(of: store.settingsRequest, initial: true) {
            guard store.settingsRequest > 0 else { return }
            if store.workspaceReady { section = "settings"; player = false }
            else { settingsOnLogin = true }
        }
        .onChange(of: section) { store.dismissCatalog(); store.detailTrack = nil; player = false; selectSection() }
        .onChange(of: store.showDownloads) { if store.showDownloads { section = "downloads"; store.showDownloads = false } }
        .onChange(of: store.showLibrary) { if store.showLibrary { player = false; queue = false; store.showLibrary = false } }
        .onChange(of: store.showConnection) { if store.showConnection { section = "connection"; store.showConnection = false } }
        .onChange(of: store.dspZoneRequest) {
            if let id = store.dspZoneRequest { dspZone = id; section = "dsp"; player = false; store.detailTrack = nil; store.dspZoneRequest = nil }
        }
        .onChange(of: store.query) { if !store.query.isEmpty { section = "search"; player = false }; store.searchChanged() }
        .onChange(of: store.connected) {
            if store.connected, section == "connection" { section = defaultSection }
            if !store.connected { queue = false }
        }
        .onChange(of: store.collection.playlists.map(\.id)) { if section.hasPrefix("playlist:"), !store.collection.playlists.contains(where: { "playlist:\($0.id)" == section }) { section = "library" } }
        .alert(renaming == nil ? "新建歌单" : "重命名歌单", isPresented: $editing) {
            TextField("歌单名称", text: $playlistName)
            Button("取消", role: .cancel) {}
            Button("保存") { savePlaylist() }.disabled(playlistName.trimmingCharacters(in: .whitespaces).isEmpty)
        }
        .confirmationDialog("删除这个歌单？", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible) {
            Button("删除歌单", role: .destructive) { if let deleting { Task { await store.perform { try await store.collection.delete(deleting, store: store) } } }; deleting = nil }
        } message: { Text("歌曲文件会保留在 Core 音乐库。") }
        .sheet(isPresented: $store.openOfflineSheet) { OfflineListeningView(store: store) }
        .task { await store.prepare() }
        .task(id: "\(store.sessionID):\(store.connected)") {
            if store.connected { await store.refreshProviders() }
        }
        .frame(minWidth: 760, minHeight: 540)
        .modifier(MusicWindowAppearance())
    }
    private var defaultSection: String {
        if store.bridgeOnly { return "outputs" }
        return "home"
    }
    private var pageIdentity: String { "\(store.sessionID):\(section):\(store.detailTrack?.id ?? "")" }
    private var workspace: some View {
        ZStack {
            playbackWorkspace
        }.animation(reduceMotion ? nil : .spring(duration: 0.54, bounce: 0.08), value: player)
    }
    @ViewBuilder private var playbackWorkspace: some View {
        if player {
            NowPlayingView(store: store, close: { player = false }, openQueue: { queue.toggle() }, artworkMotion: artworkMotion)
                .overlay(alignment: .trailing) {
                    ZStack(alignment: .trailing) {
                        if queue { PlaybackQueuePanel(store: store, close: { queue = false }).frame(width: 340).background(.regularMaterial).transition(.move(edge: .trailing).combined(with: .opacity)) }
                    }.animation(reduceMotion ? nil : .smooth(duration: 0.25), value: queue)
                }
                .transition(.opacity.combined(with: reduceMotion ? .identity : .scale(scale: 0.97)))
        } else { standardWorkspace.transition(.opacity) }
    }
    private var standardWorkspace: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                DesktopWorkspaceRail(store: store, section: $section, collapsed: desktopSidebarCollapsed, create: { renaming = nil; playlistName = ""; editing = true }, rename: { renaming = $0; playlistName = $0.name; editing = true }, delete: { deleting = $0 })
                VStack(spacing: 0) {
                    DesktopWorkspaceHeader(store: store, section: $section, sidebarCollapsed: $desktopSidebarCollapsed)
                    HStack(spacing: 0) {
                        NavigationStack { page }
                            .id(pageIdentity)
                            .transition(.opacity.combined(with: reduceMotion ? .identity : .offset(y: 14)))
                            .animation(reduceMotion ? nil : .smooth(duration: 0.32), value: pageIdentity)
                            .frame(maxWidth: .infinity, maxHeight: .infinity).clipped()
                        if queue && store.connected { PlaybackQueuePanel(store: store, close: { queue = false }).frame(width: 340).background(.bar).transition(.move(edge: .trailing)) }
                    }.animation(reduceMotion ? nil : .smooth(duration: 0.25), value: queue)
                    if let connectionIssue = store.connectionIssue { banner(connectionIssue, error: false) }
                    if section != "connection", let error = store.error { banner(error, error: true) }
                    if store.connected { PlaybackRecoveryBanner(store: store) }
                }.background(MusicStyle.canvas(scheme))
            }
            if store.connected && !store.bridgeOnly {
                TransportView(store: store, openPlayer: { player.toggle() }, openQueue: { queue.toggle() }, floatingBackground: true, artworkMotion: artworkMotion)
                    .overlay(alignment: .top) { Divider() }
            }
            }
    }
    @ViewBuilder private var page: some View {
        if !store.connected {
            VStack(spacing: 16) {
                ProgressView(store.awaitingSavedSession ? "正在恢复登录…" : "正在连接 Core…")
                Button("退出登录并选择 Core") { Task { await store.disconnect() } }
                    .buttonStyle(.plain).foregroundStyle(.secondary)
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        else if let track = store.detailTrack { TrackDetailView(track: track, store: store, close: { store.detailTrack = nil }) }
        else if let id = store.artistID ?? store.albumID, section != "browse" || store.artistID == nil {
            CatalogDetailView(store: store, id: id, kind: store.artistID != nil ? "artist" : "album").id(id)
        }
        else if section == "connection" { ConnectionView(store: store) }
        else if section == "outputs" { DevicesView(store: store) }
        else if section == "dsp" { DspWorkspaceView(store:store,requestedZone:dspZone) }
        else if section == "client-settings" { SettingsWorkspace(store: store, initialTab: "client-streaming") }
        else if section == "search" { SearchView(store: store) }
        else if section == "home" {
            ListeningHomeView(store: store, navigate: { section = $0 }, openPlayer: { player = true }, openDaily: openDaily)
                .padding(.horizontal, 30)
        }
        else if section == "library" { LibraryView(store: store, openDaily: openDaily) }
        else if section == "daily-playlist", let dailyPlaylist {
            DailyPlaylistPage(store: store, snapshot: dailyPlaylist, backLabel: dailyOrigin == "library" ? "返回音乐空间" : "返回首页") {
                section = dailyOrigin
            }
        }
        else if section == "stats" { ListeningStatsView(store: store).id(store.sessionID) }
        else if section == "settings" { SettingsWorkspace(store: store) }
        else if section == "browse" { LibraryBrowserView(store: store) }
        else if section == "discover" { DiscoverView(store: store) }
        else if section == "downloads" { PlaylistsView(store: store, create: { renaming = nil; playlistName = ""; editing = true }, rename: { renaming = $0; playlistName = $0.name; editing = true }, delete: { deleting = $0 }, initialTab: .downloads) }
        else if section == "playlists" { PlaylistsView(store: store, create: { renaming = nil; playlistName = ""; editing = true }, rename: { renaming = $0; playlistName = $0.name; editing = true }, delete: { deleting = $0 }, initialTab: .list) }
        else if section == "favorites" { PlaylistsView(store: store, create: { renaming = nil; playlistName = ""; editing = true }, rename: { renaming = $0; playlistName = $0.name; editing = true }, delete: { deleting = $0 }, initialTab: .favorites) }
        else { CollectionView(store: store) }
    }
    private func openDaily(_ snapshot: DailyPlaylistSnapshot) {
        dailyPlaylist = snapshot
        dailyOrigin = section
        section = "daily-playlist"
    }
    private func selectSection() {
        guard store.connected else { return }
        if section == "favorites" { Task { await store.perform { try await store.collection.refresh(store); try await store.collection.open(store.collection.favoriteID, store: store) } } }
        else if section.hasPrefix("playlist:") { let id = String(section.dropFirst(9)); Task { await store.perform { try await store.collection.open(id, store: store) } } }
        else { store.collection.selectedID = nil }
    }
    private func savePlaylist() { Task { await store.perform { if let renaming { try await store.collection.rename(renaming, name: playlistName, store: store) } else { try await store.collection.create(playlistName, store: store) } } } }
    private func banner(_ text: String, error: Bool) -> some View {
        HStack { Image(systemName: error ? "exclamationmark.circle" : "info.circle"); Text(text).font(.system(size: 10)).textSelection(.enabled); Spacer(); Button("关闭", systemImage: "xmark") { if error { store.error = nil } else { store.notice = nil } }.labelStyle(.iconOnly).buttonStyle(MusicControlStyle()) }.foregroundStyle(error ? Color.red : Color.secondary).padding(12)
    }
}

/// Keep the presentation clock live for a visible player even while typing in another app.
/// Other pages retain the reduced polling cadence when the app loses focus.
struct ListeningWindowState: Equatable {
    let visible: Bool
    let appActive: Bool

    func needsUpdates(player: Bool) -> Bool { visible && (appActive || player) }
}

/// Monitor this window, excluding menu extras, transient popovers and other apps.
private struct ListeningWindowMonitor: NSViewRepresentable {
    let changed: (ListeningWindowState) -> Void
    func makeNSView(context: Context) -> WindowProbe { WindowProbe(changed: changed) }
    func updateNSView(_ view: WindowProbe, context: Context) {}
    final class WindowProbe: NSView {
        let changed: (ListeningWindowState) -> Void
        init(changed: @escaping (ListeningWindowState) -> Void) { self.changed = changed; super.init(frame: .zero) }
        required init?(coder: NSCoder) { nil }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let center = NotificationCenter.default
            center.removeObserver(self)
            guard let window else { return }
            for event in [NSWindow.didChangeOcclusionStateNotification, NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification] {
                center.addObserver(self, selector: #selector(syncVisibility), name: event, object: window)
            }
            for event in [NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification,
                          NSApplication.didHideNotification, NSApplication.didUnhideNotification] {
                center.addObserver(self, selector: #selector(syncVisibility), name: event, object: NSApp)
            }
            syncVisibility()
        }
        @objc private func syncVisibility() {
            DispatchQueue.main.async { [weak self] in
                guard let self, let window = self.window else { return }
                let visible = !NSApp.isHidden && window.isVisible && !window.isMiniaturized
                    && window.occlusionState.contains(.visible)
                self.changed(ListeningWindowState(visible: visible, appActive: NSApp.isActive))
            }
        }
    }
}
