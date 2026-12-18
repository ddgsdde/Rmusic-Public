import SwiftUI

struct ProviderLibraryView: View {
    let store: MusicStore
    let providerID: String
    var playlist: JSONValue?
    var close: (() -> Void)?
    @StoredState private var resource = ResourceStore()
    @StoredState private var selected: JSONValue?
    @StoredState private var page = 1
    @StoredState private var refresh = 0
    @StoredState private var offsets = [1: 0]
    @StoredState private var lastRefresh = 0
    @StoredState private var collection = "all"
    @StoredState private var displayed = DisplayedPlaylistPages()
    @StoredState private var displayedScope: String?
    @StoredState private var loadedKey: String?
    @StoredState private var action: ProviderPlaylistRequest?
    @StoredState private var progress = ""
    private var pagination: ProviderPagination? { try? ProviderPagination(page: page, response: resource.value) }
    private var active: JSONValue? { selected ?? playlist }
    private var path: String {
        let suffix = active.map { "/\($0["id"].text.pathComponentEncoded)/tracks" } ?? ""
        return apiQuery("/providers/\(providerID.pathComponentEncoded)/playlists" + suffix, ["page": String(page), "collection": collection])
    }
    private var providerScope: String {
        let descriptor = store.providerDescriptors.first { $0["id"].text == providerID } ?? .null
        return "/platform-recommendations/lists/\(descriptor["version"].text.pathComponentEncoded)/\(descriptor["account_context"].text.pathComponentEncoded)"
    }
    private var pageKey: String { providerScope + path }
    private var playlistScope: String { "\(store.sessionID):\(providerScope)/\(providerID)/\(active?["id"].text ?? "")" }
    private var loadKey: String { "\(store.sessionID):\(pageKey):\(refresh)" }
    private var ready: Bool {
        loadedKey == loadKey && !resource.loading && action == nil && store.canPlay &&
            displayed.pages[page] != nil && resource.value["playlist_id"].string == active?["id"].string
    }
    private func begin(append: Bool = false, selection: (row: Int, trackID: String)? = nil) {
        guard ready, let playlist = active?["id"].string else { return }
        action = ProviderPlaylistRequest(provider: providerID, playlist: playlist, session: store.sessionID,
            zoneID: store.selectedZoneID, displayed: displayed, page: page, append: append, selection: selection)
    }
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private func playlistHeader(_ list: JSONValue) -> some View {
        HStack(spacing: 22) {
            ArtworkView(track: tracks.first, store: store, radius: 14).frame(width: 120, height: 120)
                .shadow(color: .black.opacity(0.13), radius: 10, y: 6)
            VStack(alignment: .leading, spacing: 9) {
                HStack {
                    Text(store.sourceName(providerID)).font(.caption.bold()).foregroundStyle(MusicStyle.accent)
                    Text(playlistTrackCount).font(.caption).foregroundStyle(.secondary)
                }
                Text(list["name"].text).font(.system(size: 28, weight: .bold)).lineLimit(2)
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) { playlistButtons(list) }
                    VStack(alignment: .leading) { playlistButtons(list) }
                }
            }
            Spacer(minLength: 0)
            Button { refresh += 1 } label: { Image(systemName: "arrow.clockwise") }.help("更新内容").disabled(action != nil).buttonStyle(MusicControlStyle())
        }.padding(18).background(LinearGradient(colors: [MusicStyle.accent.opacity(0.13), MusicStyle.accent.opacity(0.025)], startPoint: .topLeading, endPoint: .bottomTrailing), in: RoundedRectangle(cornerRadius: 20))
    }
    @ViewBuilder private func playlistButtons(_ list: JSONValue) -> some View {
        Button("播放全部", systemImage: "play.fill") { begin() }
            .buttonStyle(.borderedProminent).buttonBorderShape(.capsule).disabled(!ready)
        Button("全部入队", systemImage: "text.badge.plus") { begin(append: true) }.disabled(!ready)
        Button("导入并绑定歌单", systemImage: "arrow.down.circle") { Task { await bind(list) } }
    }
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                if close != nil || selected != nil { Button("返回", systemImage: "chevron.left") { action = nil; if selected != nil { selected = nil; page = 1 } else { close?() } }.buttonStyle(MusicControlStyle()) }
                if let active { playlistHeader(active) } else { FeatureHeader(title: "在线歌单", loading: resource.loading) { refresh += 1 } }
                ResourceNotice(resource: resource)
                if active == nil { ThemePicker("云端歌单分类", selection: $collection) { Text("全部").tag("all"); Text("自建歌单").tag("created"); Text("收藏歌单").tag("collected") }.pickerStyle(.segmented).frame(maxWidth: 360) }
                if active != nil {
                    if action != nil { HStack { ProgressView().controlSize(.small); Text(progress).font(.caption); Button("取消") { action = nil } } }
                    SelectableTrackList(tracks: tracks, store: store, startIndex: offsets[page] ?? 0,
                        serverSorted: true, playRow: { track, row in
                            begin(selection: (row, track.id))
                        }).disabled(resource.loading || action != nil)
                } else {
                    ForEach(Array(resource.value["items"].array.enumerated()), id: \.offset) { _, item in
                        Button { selected = item; page = 1 } label: { HStack { Image(systemName: "music.note.list"); Text(item["name"].text); Spacer(); if item["track_count_known"] != .bool(false) { Text("\(item["track_count"].integer) 首").foregroundStyle(.secondary) }; Image(systemName: "chevron.right") }.padding(18) }.buttonStyle(.plain)
                    }
                }
                if resource.loading && resource.value == .null {
                    ForEach(0..<5, id: \.self) { _ in
                        HStack { RoundedRectangle(cornerRadius: 9).frame(width: 44, height: 44)
                            VStack(alignment: .leading) { Capsule().frame(width: 186, height: 10); Capsule().frame(width: 118, height: 9) }
                        }.foregroundStyle(.quaternary).accessibilityHidden(true)
                    }
                } else if !resource.loading && resource.error == nil && resource.value["items"].array.isEmpty {
                    ContentUnavailableView(pagination?.next == nil ? "此页没有内容" : "本页暂无可用歌曲，可继续翻页", systemImage: "music.note.list")
                }
                paginationControls
            }.padding(28).animation(reduceMotion ? nil : .smooth(duration: 0.32), value: active?["id"].text)
        }.onChange(of: collection) { page = 1 }
        .task(id: loadKey) {
            let key = loadKey
            let manual = refresh != lastRefresh
            lastRefresh = refresh
            loadedKey = nil
            if manual || displayedScope != playlistScope {
                displayed = .init()
                displayedScope = playlistScope
                offsets = [1: 0]
            }
            guard await resource.load(path, store: store, identity: pageKey, snapshot: pageKey, reuseFor: manual ? nil : 30),
                  !Task.isCancelled, key == loadKey else { return }
            if active != nil { displayed.record(resource.value, page: page) }
            loadedKey = key
        }
        .onChange(of: playlistScope) { action = nil; if active != nil { page = 1 } }
        .task(id: action?.id) { if let action { await bulk(action) } }
        .onChange(of: store.sessionID) { action = nil; selected = nil; page = 1; displayed = .init() }
    }
    private var paginationControls: some View {
        HStack { Button("上一页") { page -= 1 }.disabled(page <= 1 || resource.loading); Spacer(); Text("第 \(page) 页"); Spacer(); Button("下一页") { if let next = pagination?.next { offsets[next] = (offsets[page] ?? 0) + tracks.count; page = next } }.disabled(pagination?.next == nil || resource.loading) }.disabled(action != nil)
    }
    private var tracks: [Track] { (try? resource.value["items"].decode([Track].self)) ?? [] }
    private var playlistTrackCount: String {
        let pageCount = "本页 \(tracks.count) 首"
        if let total = providerPlaylistExactTotal(resource.value, provider: providerID, page: page), page == 1 || resource.value["total_known"] == .bool(true) {
            return "共 \(total) 首 · \(pageCount)"
        }
        return pagination?.next == nil ? pageCount : "\(pageCount) · 还有下一页"
    }
    private func bulk(_ request: ProviderPlaylistRequest) async {
        defer { if action?.id == request.id { action = nil; progress = "" } }
        await store.perform {
            try await request.submit(to: store, current: {
                action?.id == request.id && loadedKey == loadKey && active?["id"].string == request.playlist
            }) { count, total in
                if action?.id == request.id {
                    progress = total.map { "已读取 \(count) / \($0) 首" } ?? "已读取 \(count) 首"
                }
            }
        }
    }
    private func bind(_ playlist: JSONValue) async {
        await store.perform {
            _ = try await store.api("/playlists/bind", method: "POST", body: .object(["provider": .string(providerID), "playlist_id": playlist["id"], "auto_sync": .bool(true)]))
            try await store.collection.refresh(store)
            store.notice = "歌单已绑定，后台同步进度可在任务中查看。"
        }
    }
}
