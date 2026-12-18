import SwiftUI

struct CollectionView: View {
    @Bindable var store: MusicStore
    var onBack: (() -> Void)? = nil
    @StoredState private var binding = false
    @StoredState private var editing = false
    @Environment(\.colorScheme) private var scheme
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                if let onBack {
                    HStack {
                        Button("全部歌单", systemImage: "chevron.left", action: onBack)
                            .buttonStyle(MusicControlStyle())
                        Spacer()
                        if let id = store.collection.selectedID {
                            Button("播放全部", systemImage: "play.fill") { Task { await store.playPlaylist(id) } }
                                .buttonStyle(WorkspacePrimaryButton())
                                .disabled(!store.canPlay)
                        }
                    }
                }
                HStack(spacing: 22) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 18)
                            .fill(LinearGradient(colors: [MusicStyle.accent.opacity(0.26), MusicStyle.accent.opacity(0.08)], startPoint: .topLeading, endPoint: .bottomTrailing))
                            .overlay(RoundedRectangle(cornerRadius: 18).strokeBorder(MusicStyle.accent.opacity(0.24)))
                        Image(systemName: store.collection.selectedID == store.collection.favoriteID ? "heart.fill" : "music.note.list")
                            .font(.system(size: 40, weight: .light))
                            .foregroundStyle(MusicStyle.accent)
                    }.frame(width: 112, height: 112)
                    VStack(alignment: .leading, spacing: 10) {
                        Text(store.collection.name.isEmpty ? "歌单" : store.collection.name)
                            .font(.system(size: 28, weight: .semibold, design: .serif)).lineLimit(2)
                        Text("\(store.collection.total) 首 · 同步至你的 Core")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if onBack == nil, let id = store.collection.selectedID {
                        Button("播放全部", systemImage: "play.fill") { Task { await store.playPlaylist(id, sort: store.collection.sort) } }
                            .buttonStyle(WorkspacePrimaryButton())
                            .disabled(!store.canPlay)
                    }
                    if store.collection.selectedID == store.collection.favoriteID { Button("云端绑定") { binding = true }.popover(isPresented: $binding) { FavoritesBindingView(store: store, close: { binding = false }) } }
                    if let id = store.collection.selectedID { PlaylistExportButton(store: store, id: id, name: store.collection.name) }
                    if store.collection.selectedID != store.collection.favoriteID,
                       store.collection.playlists.first(where: { $0.id == store.collection.selectedID })?.smart_query == nil {
                        Button("编辑歌单", systemImage: "pencil") { editing = true }
                    }
                }
                .padding(18)
                .background(MusicStyle.elevated(scheme), in: RoundedRectangle(cornerRadius: 18))
                .overlay(RoundedRectangle(cornerRadius: 18).strokeBorder(MusicStyle.cardBorder(scheme)))
                CatalogSortPicker(title: "排序整个歌单", value: Binding(get: { store.collection.sort }, set: { value in store.collection.sort = value; if let id = store.collection.selectedID { Task { await store.perform { try await store.collection.open(id, store: store, page: 0) } } } }), options: trackSortOptions, defaultLabel: store.collection.selectedID == store.collection.favoriteID ? "最近加入我喜欢" : nil)
                if let id = store.collection.selectedID { PlaylistSyncStatusView(store: store, id: id) }
                if store.collection.loading && store.collection.tracks.isEmpty { ProgressView().frame(maxWidth: .infinity).padding(40) }
                else if store.collection.tracks.isEmpty { ContentUnavailableView("歌单为空", systemImage: "heart", description: Text("在歌曲旁点亮爱心，或通过右键菜单添加到歌单。")) }
                SelectableTrackList(tracks: store.collection.tracks, store: store, startIndex: store.collection.page * 100,
                    playlist: store.collection.selectedPlaylist, serverSorted: true, playRow: { track, row in
                        guard let id = store.collection.selectedID else { return }
                        let sort = store.collection.sort, offset = store.collection.page * 100
                        Task { await store.playPlaylist(id, sort: sort, starting: track.id, pageOffset: offset, row: row) }
                    })
                PageControls(page: store.collection.page, total: store.collection.total, loading: store.collection.loading) { page in
                    if let id = store.collection.selectedID { Task { await store.perform { try await store.collection.open(id, store: store, page: page) } } }
                }
            }.padding(30)
        }.rememberPageScroll(store, key: "collection:\(store.collection.selectedID ?? ""):\(store.collection.page)")
        .scrollIndicators(.hidden)
        .sheet(isPresented: $editing) { if let id = store.collection.selectedID { PlaylistEditorView(store: store, id: id, close: { editing = false }) } }
    }
}
