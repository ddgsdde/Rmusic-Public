import SwiftUI

/// A single paged collection; changing location releases the previous page.
struct LibraryBrowserView: View {
    let store: MusicStore
    @StoredState private var filters: [String:String] = [:]
    @StoredState private var manageFiles = false
    @StoredState private var storage = "owned"
    @StoredState private var kind = "albums"
    @StoredState private var selectedID = ""
    @StoredState private var selectedName = ""
    @StoredState private var page = 0
    @StoredState private var resource = ResourceStore()
    @StoredState private var refreshID = UUID()
    @StoredState private var playback = WorkflowAction()
    @StoredState private var filtersExpanded = false
    @StoredState private var selectingCatalog = false
    @StoredState private var pickedCatalog: Set<String> = []
    @StoredState private var mergePreview: JSONValue = .null
    @StoredState private var managedCatalogID = ""
    @StoredState private var catalogAction = WorkflowAction()
    @Environment(\.colorScheme) private var scheme
    private var showingTracks: Bool { kind == "tracks" || !selectedID.isEmpty }
    private var query: [String: String] {
        ["storage": storage, "album_id": kind == "albums" ? selectedID : "",
         "artist_id": kind == "artists" ? selectedID : "", "folder": kind == "folders" ? selectedID : ""]
          .merging(filters.filter { !$0.value.isEmpty }) { _, value in value }
    }
    private var path: String {
        let endpoint = kind == "folders" && selectedID.isEmpty ? "folders" : showingTracks ? "tracks" : kind
        var parameters = query
        parameters["limit"] = "50"; parameters["offset"] = String(page * 50)
        return apiQuery("/library/\(endpoint)", parameters)
    }
    var body: some View {
        ZStack {
            listing
                .opacity(store.artistID == nil ? 1 : 0)
                .allowsHitTesting(store.artistID == nil)
                .accessibilityHidden(store.artistID != nil)
            if let id = store.artistID {
                CatalogDetailView(store: store, id: id, kind: "artist").id(id)
            }
        }
    }
    private var listing: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .center, spacing: 12) {
                        libraryTitleGroup
                        Spacer(minLength: 8)
                        browseKindPicker
                        storagePicker
                        libraryActions
                    }
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(alignment: .center, spacing: 12) {
                            libraryTitleGroup
                            Spacer(minLength: 8)
                            libraryActions
                        }
                        HStack(spacing: 10) {
                            browseKindPicker
                            storagePicker
                            Spacer(minLength: 0)
                        }
                    }
                }

                if filtersExpanded && kind != "folders" {
                    VStack(alignment: .leading, spacing: 14) {
                        LibraryQueryControls(store: store, values: $filters, grouped: !showingTracks)
                    }
                    .padding(16)
                    .background(MusicStyle.elevated(scheme), in: RoundedRectangle(cornerRadius: 16))
                    .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(MusicStyle.cardBorder(scheme)))
                    .transition(.opacity.combined(with: .move(edge: .top)))
                }

                ResourceNotice(resource: resource)
                if !selectedID.isEmpty {
                    HStack { Button("返回全部", systemImage: "chevron.left") { resetLocation() }; Text(selectedName).font(.title2.bold()).lineLimit(2); Spacer() }
                }
                if showingTracks && !selectedID.isEmpty, let anchor = tracks.first {
                    if kind == "albums" {
                        CatalogTextLink(track: anchor, store: store, albumCredit: AlbumArtistCredit(anchor)).font(.callout)
                    } else { RelatedCatalogLinks(track: anchor, store: store) }
                }
                if kind == "albums" && selectedID.isEmpty && resource.value["unassigned_total"].integer > 0 {
                    Button("未归属专辑 · \(resource.value["unassigned_total"].integer) 首") { kind = "tracks"; resetLocation(); filters["album_status"] = "unassigned" }
                        .buttonStyle(MusicControlStyle()).foregroundStyle(MusicStyle.accent).font(.caption)
                }
                if showingTracks {
                    HStack {
                        Button(playback.busy ? "正在准备…" : "播放全部", systemImage: "play.fill") {
                            let query = path
                            playback.run(store: store, operation: { try await store.playLibraryQuery(query) })
                        }.buttonStyle(WorkspacePrimaryButton()).disabled(tracks.isEmpty || !store.canPlay || playback.busy)
                        if playback.busy { Button("取消") { playback.cancel() } }
                        if let error = playback.error { Text(error).font(.caption).foregroundStyle(.secondary) }
                    }
                    SelectableTrackList(tracks: tracks, store: store, startIndex: page * 50, showCatalogDetails: true)
                } else if kind == "folders" {
                    LazyVStack(spacing: 12) { ForEach(Array(resource.value["items"].array.enumerated()), id: \.offset) { _, item in
                        Button { selectedID = item["path"].text; selectedName = item["name"].text; page = 0 } label: {
                            FeatureCard { HStack { Image(systemName: "folder").font(.title2); Text(item["name"].text); Spacer(); Text("\(item["track_count"].integer) 首").foregroundStyle(.secondary); Image(systemName: "chevron.right") } }
                        }.buttonStyle(.plain)
                    } }
                } else {
                    catalogSelectionBar
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 150, maximum: 190), spacing: 22)], alignment: .leading, spacing: 24) {
                        ForEach(Array(resource.value["items"].array.enumerated()), id: \.offset) { _, item in
                            let itemID = item["id"].text
                            Button {
                                if selectingCatalog {
                                    if !pickedCatalog.insert(itemID).inserted { pickedCatalog.remove(itemID) }
                                } else if kind == "artists" {
                                    Task {
                                        let artist = CatalogReference(id: itemID, name: item["name"].text, detail: item["source"].text)
                                        await store.openCatalogReference(artist, track: catalogSummary(item), album: false)
                                    }
                                } else { selectedID = itemID; selectedName = item[kind == "albums" ? "title" : "name"].text; page = 0 }
                            } label: {
                                VStack(alignment: .leading, spacing: 9) {
                                    ArtworkView(track: artwork(item), store: store, radius: kind == "artists" ? 75 : 12).frame(width: 150, height: 150)
                                        .overlay(alignment: .topTrailing) {
                                            if selectingCatalog {
                                                Image(systemName: pickedCatalog.contains(itemID) ? "checkmark.circle.fill" : "circle")
                                                    .font(.title3.weight(.semibold)).foregroundStyle(MusicStyle.accent)
                                                    .padding(5).background(.regularMaterial, in: Circle()).padding(6)
                                                    .accessibilityHidden(true)
                                            }
                                        }
                                    Text(item[kind == "albums" ? "title" : "name"].text).font(.headline).lineLimit(2)
                                    if kind == "albums" { HStack { Text(item["release_date"].text.isEmpty ? "发行日期未知" : item["release_date"].text); NewMusicBadge(date: item["release_date"].text, album: true) }.font(.caption2).foregroundStyle(.secondary) }
                                    HStack(spacing: 4) {
                                        if !item["artist"].text.isEmpty {
                                            if selectingCatalog { Text(item["artist"].text) }
                                            else {
                                                let track = catalogSummary(item)
                                                CatalogTextLink(track: track, store: store, albumCredit: AlbumArtistCredit(track, releaseID: itemID))
                                            }
                                            Text("·")
                                        }
                                        Text("\(item["track_count"].integer) 首")
                                    }.font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                }.frame(width: 150)
                            }.buttonStyle(MusicButtonStyle()).accessibilityAddTraits(pickedCatalog.contains(itemID) ? .isSelected : [])
                                .contextMenu {
                                    if store.user["role"].text == "admin", !selectingCatalog {
                                        Button("管理合并") { managedCatalogID = itemID }
                                    }
                                }
                        }
                    }
                }
                if resource.value["items"].array.isEmpty && !resource.loading { ContentUnavailableView("这里还没有音乐", systemImage: "music.note", description: Text("添加曲库目录或连接在线音源后再来看看。")) }
                HStack { Button("上一页") { page -= 1 }.disabled(page == 0 || resource.loading); Spacer(); Text("第 \(page + 1) 页").font(.caption); Spacer(); Button("下一页") { page += 1 }.disabled((page + 1) * 50 >= resource.value["total"].integer || resource.loading) }
            }.padding(30)
        }.task(id: "\(store.sessionID):\(path):\(refreshID)") { await load() }
        .sheet(isPresented: $manageFiles) { LibraryFilesView(store: store, storage: storage) }
        .sheet(isPresented: Binding(get: { mergePreview != .null }, set: { if !$0 { mergePreview = .null } })) {
            VStack(alignment: .leading, spacing: 14) {
                Text("合并\(catalogLabel)").font(.headline)
                Text("确认这些条目对应同一\(catalogLabel)。合并后共用资料页，原有曲目和聆听历史会保留。").font(.callout)
                ScrollView {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(Array(mergePreview["items"].array.enumerated()), id: \.offset) { _, item in
                            Text(item["name"].text + " · " + item["source"].text)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.frame(maxHeight: 240)
                WorkflowNotice(action: catalogAction)
                HStack {
                    Spacer()
                    Button("取消") { mergePreview = .null }.disabled(catalogAction.busy)
                    Button("确认合并") { mergeCatalog(confirm: true) }.buttonStyle(.borderedProminent).disabled(catalogAction.busy)
                }
            }.padding(24).frame(width: 460)
        }
        .sheet(isPresented: Binding(get: { !managedCatalogID.isEmpty }, set: { if !$0 { managedCatalogID = "" } })) {
            VStack(alignment: .leading, spacing: 16) {
                HStack {
                    Text("管理\(catalogLabel)合并").font(.headline)
                    Spacer()
                    Button("完成") { managedCatalogID = "" }
                }
                ScrollView {
                    CatalogSourcesView(store: store, kind: kind == "albums" ? "album" : "artist", id: managedCatalogID) {
                        refreshID = UUID()
                    }
                }
            }.padding(24).frame(width: 490, height: 390)
        }
        .onChange(of: storage) { if storage.isEmpty && kind == "folders" { kind = "albums" }; resetLocation() }
        .onChange(of: kind) { resetLocation(); if kind != "tracks" { filters.removeValue(forKey: "album_status") } }.onChange(of: filters) { page = 0 }
        .onChange(of: path) { playback.cancel(); catalogAction.cancel(); pickedCatalog = []; mergePreview = .null }
        .onDisappear { playback.cancel(); catalogAction.cancel() }
    }
    private var tracks: [Track] { (try? resource.value["items"].decode([Track].self)) ?? [] }
    private var activeFilterCount: Int { filters.values.filter { !$0.isEmpty }.count }
    private var libraryTitleGroup: some View {
        HStack(spacing: 10) {
            Text("曲库").font(.system(size: 30, weight: .semibold, design: .serif))
            Text("\(resource.value["total"].integer) 项").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            if resource.loading { ProgressView().controlSize(.small) }
        }
    }
    private var browseKindPicker: some View {
        ThemePicker("浏览方式", selection: $kind) {
            Text("专辑").tag("albums")
            Text("艺术家").tag("artists")
            Text("歌曲").tag("tracks")
            if !storage.isEmpty && store.user["role"].text != "external" { Text("文件夹").tag("folders") }
        }.pickerStyle(.segmented).labelsHidden().fixedSize(horizontal: true, vertical: false)
    }
    private var storagePicker: some View {
        ThemePicker("存储来源", selection: $storage) {
            Text("全部本地").tag("owned")
            Text("目录").tag("local")
            Text("缓存").tag("cache")
        }.pickerStyle(.segmented).labelsHidden().fixedSize(horizontal: true, vertical: false)
    }
    private var libraryActions: some View {
        HStack(spacing: 10) {
            if kind != "folders" {
                Button {
                    withAnimation(.easeInOut(duration: 0.18)) { filtersExpanded.toggle() }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "line.3.horizontal.decrease.circle")
                        Text(activeFilterCount > 0 ? "筛选 (\(activeFilterCount))" : "筛选")
                    }
                    .font(.system(size: 12, weight: .medium))
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(filtersExpanded || activeFilterCount > 0 ? MusicStyle.accent.opacity(0.16) : MusicStyle.elevated(scheme), in: Capsule())
                    .overlay(Capsule().strokeBorder(filtersExpanded || activeFilterCount > 0 ? MusicStyle.accent.opacity(0.45) : MusicStyle.cardBorder(scheme)))
                    .foregroundStyle(filtersExpanded || activeFilterCount > 0 ? MusicStyle.accent : .primary)
                }.buttonStyle(.plain)
            }
            if (storage == "local" || storage == "cache") && store.user["role"].text == "admin" {
                Button("整理文件", systemImage: "folder.badge.gearshape") { manageFiles = true }
                    .labelStyle(.iconOnly)
                    .buttonStyle(MusicControlStyle())
                    .help("编辑与清理文件")
            }
            Button("刷新曲库", systemImage: "arrow.clockwise") { refreshID = UUID() }
                .labelStyle(.iconOnly)
                .buttonStyle(MusicControlStyle())
                .disabled(resource.loading)
        }
    }
    private func load() async { await resource.load(path, store: store) }
    private var catalogLabel: String { kind == "albums" ? "专辑" : "歌手" }
    @ViewBuilder private var catalogSelectionBar: some View {
        if !resource.value["items"].array.isEmpty {
            let canMerge = store.user["role"].text == "admin" || store.user["scopes"].array.contains(.string("library"))
            let keys = Set(resource.value["items"].array.map { $0["id"].text })
            HStack(spacing: 10) {
                Button(selectingCatalog ? "退出多选" : "多选", systemImage: "checklist") {
                    selectingCatalog.toggle(); pickedCatalog = []
                }
                if selectingCatalog {
                    Text("已选 \(pickedCatalog.count) 项").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    Button(pickedCatalog == keys ? "清空选择" : "全选本页") { pickedCatalog = pickedCatalog == keys ? [] : keys }
                    Button("播放所选", systemImage: "play.fill") { actOnCatalog(.play) }
                        .disabled(pickedCatalog.isEmpty || !store.canPlay)
                    Menu("批量操作") {
                        Button("下一首播放") { actOnCatalog(.next) }.disabled(!store.canPlay)
                        Button("加入队列") { actOnCatalog(.append) }.disabled(!store.canPlay)
                        Menu("添加到歌单") {
                            let editable = store.collection.playlists.filter { $0.smart_query == nil }
                            if editable.isEmpty { Text("暂无可写入的歌单") }
                            ForEach(editable) { target in
                                Button(target.name) { actOnCatalog(.playlist(target)) }
                            }
                        }
                        Button("下载所选") { actOnCatalog(.download) }
                        if canMerge {
                            Divider()
                            Button("合并\(catalogLabel)") { mergeCatalog() }.disabled(!(2...32).contains(pickedCatalog.count))
                        }
                    }.disabled(pickedCatalog.isEmpty || !store.connected)
                }
                Spacer()
            }.controlSize(.small).disabled(catalogAction.busy || resource.loading)
            WorkflowNotice(action: catalogAction)
        }
    }
    private enum CatalogOperation { case play, next, append, playlist(Playlist), download }
    private func actOnCatalog(_ operation: CatalogOperation) {
        let field = kind == "albums" ? "album_id" : "artist_id"
        let paths = resource.value["items"].array.map { $0["id"].text }.filter(pickedCatalog.contains).map { id in
            var parameters = query
            parameters[field] = id
            return apiQuery("/library/tracks", parameters)
        }
        let destination = store.zone?.id
        catalogAction.run(store: store, operation: {
            let tracks = try await selectedCatalogTracks(paths, store: store)
            switch operation {
            case .playlist(let target):
                try await store.collection.change(tracks, playlist: target, store: store)
            case .download:
                try await store.downloads.queue(tracks.map(\.id), store: store)
            case .play, .next, .append:
                guard let zone = store.zone, zone.id == destination else { throw CancellationError() }
                switch operation {
                case .play:
                    try await store.requireUngrouped(zone.id)
                    try Task.checkCancellation()
                    guard store.zone?.id == destination else { throw CancellationError() }
                    if store.outputs.roaming { store.travel.remember(tracks) }
                    try await store.startQueuePlayback([
                        "track_ids": .array(tracks.map { .string($0.id) }), "shuffle": .bool(false), "queue_index": .number(0)
                    ], on: zone, index: 0)
                case .next: try await store.appendTracks(tracks, next: true)
                default: try await store.appendTracks(tracks, next: false)
                }
            }
            return .number(Double(tracks.count))
        }) { result in catalogAction.notice = "已处理 \(result.integer) 首歌曲" }
    }
    private func mergeCatalog(confirm: Bool = false) {
        let ids = resource.value["items"].array.map { $0["id"].text }.filter(pickedCatalog.contains)
        guard let first = ids.first, ids.count > 1 else { return }
        var body: [String: JSONValue] = ["other_ids": .array(ids.dropFirst().map(JSONValue.string))]
        if confirm { body["expected_revision"] = mergePreview["revision"] }
        let entity = kind == "albums" ? "album" : "artist"
        catalogAction.send("/library/catalog/\(entity)/\(first.pathComponentEncoded)/merge", body: .object(body), store: store) { value in
            if confirm {
                catalogAction.notice = "已合并 \(value["items"].array.count) 个\(catalogLabel)条目"
                pickedCatalog = []; selectingCatalog = false; mergePreview = .null; refreshID = UUID()
            } else {
                catalogAction.notice = nil
                mergePreview = value
            }
        }
    }
    private func resetLocation() { selectedID = ""; selectedName = ""; page = 0 }
    private func artwork(_ item: JSONValue) -> Track {
        Track(id: item["id"].text, title: item[kind == "albums" ? "title" : "name"].text, artist: item["artist"].text, album: item["title"].text, duration: 0, format: "", sample_rate: 0, bit_depth: 0, cover_url: item[kind == "albums" ? "cover_url" : "image_url"].string)
    }
}
