import SwiftUI

/// Album-led home. All artwork and counters come from the current Core account.
struct ListeningHomeView: View {
    let store: MusicStore
    let navigate: (String) -> Void
    let openPlayer: () -> Void
    let openDaily: (DailyPlaylistSnapshot) -> Void
    @StoredState private var daily = ResourceStore()
    @StoredState private var home = ResourceStore()
    @StoredState private var stats = ResourceStore()
    @StoredState private var listening = ResourceStore()
    @StoredState private var preferences = ResourceStore()
    @StoredState private var featuredOnline = ResourceStore()
    @StoredState private var layout = NativeHomeLayout()
    @StoredState private var customizing = false
    @StoredState private var layoutAction = WorkflowAction()
    @State private var homeRefresh = 0
    @Environment(\.colorScheme) private var scheme
    private var tracks: [Track] { Array(((try? home.value["tracks"].decode([Track].self)) ?? []).prefix(12)) }
    private var albums: [HomeAlbum] { home.value["albums"].array.prefix(12).compactMap(HomeAlbum.init) }
    private var recent: [Track] { recentListeningTracks(listening.value) }
    private var featured: Track? { store.zone?.track ?? recent.first ?? tracks.first ?? albums.first?.track }
    var body: some View {
        GeometryReader { geometry in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 22) {
                    DesktopHomeHero(store: store, daily: daily, width: geometry.size.width, open: openDaily,
                                    resume: { resume() }, edit: { customizing.toggle() }, editing: customizing)
                    if customizing { layoutControls }
                    else if layout.hidden.contains("daily") {
                        DailyPlaylistSection(store: store, coverSize: coverSize(geometry.size.width), open: openDaily, exploration: true)
                    }
                    ForEach(layout.order.filter { !layout.hidden.contains($0) }, id: \.self) { section in
                        homeModule(section, width: geometry.size.width)
                    }
                    if store.connected, store.coreReachable, home.error != nil {
                        HStack {
                            Text("最近专辑和常听曲目暂时无法刷新").font(.caption).foregroundStyle(.secondary)
                            Button("重试") { homeRefresh += 1 }.disabled(home.loading)
                        }
                    }
                }.padding(.bottom, 20)
            }.scrollIndicators(.hidden).rememberPageScroll(store, key: "listening-home")
        }.task(id: "\(store.sessionID):\(store.connected):\(store.coreReachable):\(store.uiActive):\(store.systemSleeping):\(homeRefresh)") { await load() }
            .task(id: store.listeningStatsRefreshID) { await stats.followListeningStats(apiQuery("/stats", ["period_days": "1"]), store: store) }
            .task(id: store.listeningStatsRefreshID) { await loadRecent() }
            .task(id: store.sessionID) {
                if await preferences.load("/preferences", store: store) {
                    layout = NativeHomeLayout(preferences.value["home_layout"])
                }
            }
            .task(id: "\(store.sessionID):\(layout.hidden.contains("featured")):\(store.providerDescriptors.map { $0["id"].text })") {
                if !layout.hidden.contains("featured"),
                   let provider = store.providerDescriptors.first(where: { $0["capabilities"].array.contains(.string("recommendations")) }) {
                    await featuredOnline.load("/providers/\(provider["id"].text.pathComponentEncoded)/recommendations?page=1", store: store)
                }
            }
    }
    private var layoutControls: some View {
        FeatureCard {
            ForEach(Array(layout.order.enumerated()), id: \.element) { index, id in
                HStack {
                    Toggle(NativeHomeLayout.labels.first { $0.0 == id }?.1 ?? id,
                           isOn: Binding(get: { !layout.hidden.contains(id) }, set: { layout.setVisible(id, $0) }))
                    Spacer()
                    if ["albums","recent_albums","rediscover_albums"].contains(id) {
                        Picker("列数", selection: Binding(get: { layout.columns[id] ?? 0 }, set: { layout.columns[id] = $0 == 0 ? nil : $0 })) {
                            Text("自动").tag(0)
                            ForEach(2...6, id: \.self) { Text(String($0)).tag($0) }
                        }.frame(width: 126)
                        Picker("版式", selection: Binding(get: { layout.layouts[id] ?? "grid" }, set: { layout.layouts[id] = $0 })) {
                            Text("网格").tag("grid")
                            Text("列表").tag("list")
                        }.frame(width: 112)
                    }
                    Button("上移", systemImage: "arrow.up") { withAnimation { layout.move(id, by: -1) } }.labelStyle(.iconOnly).disabled(index == 0)
                    Button("下移", systemImage: "arrow.down") { withAnimation { layout.move(id, by: 1) } }.labelStyle(.iconOnly).disabled(index + 1 == layout.order.count)
                }
            }
            Button("保存首页") {
                layoutAction.run(store: store, operation: {
                    try await store.api("/preferences", method: "PATCH", body: .object(["home_layout": try .encoded(layout)]))
                }) { _ in customizing = false }
            }.disabled(layoutAction.busy)
            WorkflowNotice(action: layoutAction)
        }
    }
    @ViewBuilder private func homeModule(_ section: String, width: CGFloat) -> some View {
        switch section {
        case "summary":
            HStack(spacing: 24) {
                Label("本地曲库 \(home.value["summary"]["total"].integer) 首", systemImage: "music.note.list")
                Label("缓存 \(home.value["summary"]["cache"].integer) 首", systemImage: "internaldrive")
                Button("今日 \(Int(stats.value["summary"]["listened_seconds"].number / 60)) 分钟", systemImage: "headphones") { navigate("stats") }.buttonStyle(.plain)
            }.font(.subheadline).foregroundStyle(.secondary)
        case "daily": DailyPlaylistSection(store: store, coverSize: coverSize(width), open: openDaily, shared: daily)
            if !customizing {
                DailyPlaylistSection(store: store, coverSize: coverSize(width), open: openDaily, exploration: true)
            }
        case "recent_tracks":
            if !recent.isEmpty {
                Text("最近播放").font(.system(size: 21, weight: .bold))
                TrackRail(tracks: recent, store: store)
            } else if listening.error != nil && store.coreReachable {
                Button("重试加载最近播放") { Task { await loadRecent() } }.disabled(listening.loading)
            }
        case "tracks":
            if !tracks.isEmpty { frequent }
        case "artists":
            let rows = home.value["artists"].array
            if !rows.isEmpty {
                Text("常听艺术家").font(.headline)
                HStack {
                    ForEach(Array(rows.prefix(6).enumerated()), id: \.offset) { _, artist in
                        Button(artist["name"].text) {
                            Task { await store.openCatalogReference(CatalogReference(id: artist["id"].text,
                                name: artist["name"].text, detail: ""), track: catalogSummary(artist), album: false) }
                        }
                    }
                }
            }
        case "featured":
            let rows = featuredOnline.value["sections"].array.flatMap { (try? $0["items"].decode([Track].self)) ?? [] }
            ProviderTrackList(title: "在线媒体精选", tracks: Array(rows.prefix(8)), store: store)
        default:
            let items = section == "albums" ? albums : home.value[section].array.compactMap(HomeAlbum.init)
            if !items.isEmpty { albumShelf(items: items, section: section, width: width) }
        }
    }
    private func columns(_ width: CGFloat) -> Int { max(3, min(6, Int(width / 155))) }
    private func coverSize(_ width: CGFloat) -> CGFloat {
        let count = columns(width)
        return max(1, (width - CGFloat(count - 1) * 16) / CGFloat(count))
    }
    private func albumShelf(items: [HomeAlbum], section: String, width: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 15) {
            HStack { Text(NativeHomeLayout.labels.first { $0.0 == section }?.1 ?? "专辑").font(.system(size: 20, weight: .semibold)); Spacer(); Button { navigate("browse") } label: { HStack(spacing: 6) { Text("本地曲库"); Image(systemName: "arrow.up.right") } }.font(.system(size: 11)).foregroundStyle(.secondary).buttonStyle(MusicControlStyle()) }
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 16, alignment: .top), count: layout.layouts[section] == "list" ? 1 : layout.columns[section] ?? columns(width)), alignment: .leading, spacing: 18) {
                ForEach(items) { album in
                    VStack(alignment: .leading, spacing: 8) {
                        HomeShelfArtwork(track: album.track, title: album.reference.name, store: store) {
                            Task { await store.openCatalogReference(album.reference, track: album.track, album: true) }
                        }.help("打开专辑 \(album.reference.name)")
                        CatalogTextLink(track: album.track, store: store, albumCredit: AlbumArtistCredit(album.track))
                            .font(.system(size: 10)).foregroundStyle(.secondary).lineLimit(1)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
            }.padding(.vertical, 5)
        }
    }
    private var frequent: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack { Text("常听曲目").font(.system(size: 20, weight: .semibold)); Spacer(); Button("音乐空间") { navigate("library") }.font(.system(size: 11)).foregroundStyle(.secondary).buttonStyle(MusicControlStyle()) }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 260), spacing: 14)], spacing: 14) {
                ForEach(tracks) { track in
                    HStack(spacing: 14) {
                        Button { playHome(track) } label: { ArtworkView(track: track, store: store, radius: 8).frame(width: 46, height: 46) }.buttonStyle(.plain).accessibilityLabel("播放 \(track.title)")
                        VStack(alignment: .leading, spacing: 5) {
                            Button(track.title) { playHome(track) }.font(.system(size: 12, weight: .medium)).lineLimit(1).buttonStyle(MusicControlStyle())
                            CatalogTextLink(track: track, store: store).font(.system(size: 10)).foregroundStyle(.secondary).lineLimit(1)
                        }
                        Spacer()
                        Button { playHome(track) } label: { Image(systemName: "play.fill").font(.system(size: 11)).foregroundStyle(MusicStyle.accent) }.buttonStyle(MusicControlStyle()).accessibilityLabel("播放 \(track.title)")
                    }.padding(14).background(MusicStyle.panel(scheme), in: RoundedRectangle(cornerRadius: 14))
                        .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(MusicStyle.cardBorder(scheme)))

                }
            }
        }
    }
    private func playHome(_ track: Track) {
        if store.canPlay { Task { await store.playList(tracks, starting: track.id) } } else { navigate("outputs") }
    }
    private func resume() {
        guard store.canPlay else { navigate("outputs"); return }
        if store.zone?.track != nil || !(store.zone?.queue.isEmpty ?? true) { Task { await store.transport("play") }; openPlayer() }
        else if let track = recent.first { Task { await store.playList(recent, starting: track.id) }; openPlayer() }
        else if let track = tracks.first { Task { await store.playList(tracks, starting: track.id) }; openPlayer() }
        else { navigate("browse") }
    }
    private func load() async {
        guard store.connected, store.coreReachable, store.uiActive, !store.systemSleeping else { return }
        await home.load("/library/home?storage=owned", store: store)
    }
    private func loadRecent() async {
        guard store.connected, store.coreReachable, !store.systemSleeping else { return }
        await listening.load("/stats/history?limit=40", store: store)
    }
}

private struct HomeAlbum: Identifiable {
    let reference: CatalogReference
    let track: Track
    var id: String { reference.id }

    init?(_ item: JSONValue) {
        guard let id = item["id"].string, !id.isEmpty else { return nil }
        reference = CatalogReference(id: id, name: item["title"].text, detail: item["source"].text)
        track = catalogSummary(item)
    }
}

func recentListeningTracks(_ history: JSONValue) -> [Track] {
    var seen: Set<String> = []
    var tracks: [Track] = []
    for row in history["items"].array {
        guard let id = row["track_id"].string, !id.isEmpty, seen.insert(id).inserted else { continue }
        var track = catalogSummary(row)
        track.cover_url = row["cover_url"].string
        tracks.append(track)
        if tracks.count == 12 { break }
    }
    return tracks
}

struct HomeShelfArtwork: View {
    let track: Track
    let title: String
    let store: MusicStore
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 8) {
                ArtworkView(track: track, store: store, radius: 13).aspectRatio(1, contentMode: .fit)
                Text(title).font(.system(size: 14, weight: .medium)).lineLimit(1)
            }.frame(maxWidth: .infinity, alignment: .leading)
        }.buttonStyle(MusicButtonStyle())
    }
}
