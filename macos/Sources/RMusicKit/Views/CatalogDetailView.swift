import SwiftUI

/// A single entity owns its biography, library and paged platform catalog.
struct CatalogDetailView: View {
    let store: MusicStore
    let id: String
    let kind: String
    @StoredState private var resource = ResourceStore()
    @StoredState private var artistProfile = ResourceStore()
    @StoredState private var sort = "default"
    @StoredState private var platformSort = "default"
    @StoredState private var page = 1
    @StoredState private var localPage = 1
    @StoredState private var provider = ""
    @StoredState private var section = "all"
    @StoredState private var expanded = false
    @StoredState private var bioSheet = false
    @StoredState private var refresh = UUID()
    @StoredState private var forceRefresh = false
    @StoredState private var editing = false
    @StoredState private var matching = false
    @Environment(\.colorScheme) private var scheme
    private var path: String { catalogDetailPath(kind: kind, id: id, options: ["artist_view": kind == "artist" ? "true" : "false", "page": String(page), "local_page": String(localPage), "provider": section == "library" ? "" : provider, "sort": sort, "platform_sort": platformSort, "remote": section == "library" ? "false" : "true"]) }
    private var hasData: Bool { if case .null = resource.value { return false }; return true }
    private var platforms: [JSONValue] { resource.value["platforms"].array }
    private var onlineRadioTracks: [Track] {
        guard kind == "artist", section != "library" else { return [] }
        for platform in platforms {
            let tracks = (try? platform["items"].decode([Track].self)) ?? []
            let playable = tracks.filter { $0.source == platform["source"].string && $0.available != false }
            if !playable.isEmpty { return Array(playable.prefix(8)) }
        }
        return []
    }
    private var local: [Track] { (try? resource.value["local"]["items"].decode([Track].self)) ?? [] }
    private var visibleLocal: [Track] {
        guard section == "all" else { return local }
        let ids = Set(platforms.flatMap { $0["items"].array.map { $0["id"].text } })
        return local.filter { $0.source == "local" || $0.provider_data?["catalog_location"].text == "local" || !ids.contains($0.id) }
    }
    private var remoteSorting: Bool { section != "library" && !platforms.isEmpty }
    private var sortOptions: [String] {
        if remoteSorting { let options = platforms.first?["sorts"].array.map(\.text) ?? []; return options.isEmpty ? ["default"] : options }
        return ["default","title","title_desc","release_new","release_old","duration","duration_desc","plays"]
    }
    private var title: String { if kind == "album", let track = try? resource.value["anchor"].decode(Track.self), !track.hasAlbum { return "未归属专辑" }; return resource.value["name"].string ?? (kind == "artist" ? store.artistName : store.albumName) ?? "音乐资料" }
    private var profile: JSONValue {
        .object(resource.value["profile"].object.merging(artistProfile.value["profile"].object) { _, enriched in enriched })
    }
    private var artwork: Track? {
        var track = (try? resource.value["anchor"].decode(Track.self)) ?? store.catalogAnchor
            ?? Track(id: id, title: title, artist: "", album: kind == "album" ? title : "", duration: 0, format: "", sample_rate: 0, bit_depth: 0)
        if let image = artistProfile.value["cached_image_url"].string ?? profile["image_url"].string, !image.isEmpty { track.cover_url = image }
        else if kind == "artist" { return nil }
        else if track.cover_url?.isEmpty != false {
            track.cover_url = (local.compactMap(\.cover_url) + platforms.flatMap { $0["items"].array.compactMap { $0["cover_url"].string } }).first { !$0.isEmpty }
        }
        return track
    }
    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 24) {
                HStack {
                    Button { Task { await store.closeAlbum() } } label: {
                        Label("返回", systemImage: "chevron.left")
                            .font(.callout.weight(.medium))
                            .padding(.horizontal, 12).padding(.vertical, 6)
                            .background(MusicStyle.elevated(scheme), in: Capsule())
                            .overlay(Capsule().strokeBorder(MusicStyle.cardBorder(scheme)))
                    }.buttonStyle(.plain).foregroundStyle(.primary)
                    Spacer()
                    if let description = profile["description"].string, !description.isEmpty {
                        Button("资料与完整简介", systemImage: "doc.text") { bioSheet = true }
                            .buttonStyle(MusicControlStyle())
                    }
                    if store.user["role"].text == "admin" {
                        Button("编辑资料", systemImage: "pencil") { editing = true }.buttonStyle(MusicControlStyle())
                    }
                    if store.user["role"].text == "admin" || store.user["scopes"].array.contains(.string("library")) {
                        Button("手动匹配", systemImage: "link") { matching = true }.buttonStyle(MusicControlStyle())
                    }
                    Button { forceRefresh = true; refresh = UUID() } label: {
                        Image(systemName: "arrow.clockwise")
                    }.buttonStyle(MusicControlStyle()).help("更新资料").accessibilityLabel("更新资料")
                }
                header
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 14) { scopeButtons; Spacer(minLength: 14); actions }
                    VStack(alignment: .leading, spacing: 12) { ScrollView(.horizontal) { scopeButtons }.scrollIndicators(.hidden).rememberPageScroll(store, key: "catalog:\(kind):\(id):\(section)"); HStack { Spacer(); actions } }
                }
                ResourceNotice(resource: resource)
                if section == "albums", let anchor = (try? resource.value["anchor"].decode(Track.self)) ?? store.catalogAnchor {
                    ArtistAlbumsView(store: store, artistID: id, anchor: anchor)
                } else {
                if section == "library" || (section == "all" && (!visibleLocal.isEmpty || resource.value["local"]["next_page"].integer > 0)) {
                    Text("本地曲库").font(.title3.weight(.semibold))
                    if visibleLocal.isEmpty { Text("本地曲库暂无曲目").foregroundStyle(.secondary) }
                    SelectableTrackList(tracks: visibleLocal, store: store, startIndex: (localPage - 1) * 50, showCatalogDetails: true, serverSorted: true)
                    if resource.value["local"]["next_page"].integer > 0 || localPage > 1 {
                        HStack { Button("上一页") { localPage -= 1 }.disabled(localPage == 1); Text("第 \(localPage) 页").font(.caption); Button("下一页") { localPage += 1 }.disabled(resource.value["local"]["next_page"].integer == 0) }.disabled(resource.loading)
                    }
                }
                if section != "library" {
                    ForEach(Array(platforms.enumerated()), id: \.offset) { _, platform in platformSection(platform) }
                    if platforms.isEmpty && !resource.loading && resource.error == nil { Text("暂无可确认的平台目录").foregroundStyle(.secondary) }
                }
                }

            }.padding(30)
        }.scrollIndicators(.hidden).onChange(of: sort) { localPage = 1 }.onChange(of: platformSort) { page = 1 }.sheet(isPresented: $editing) { MediaProfileEditor(store: store, kind: kind, id: id, close: { editing = false }, saved: { artistProfile.value = .null; forceRefresh = false; refresh = UUID() }) }
            .sheet(isPresented: $matching) {
                VStack(alignment: .leading, spacing: 16) {
                    HStack {
                        Text("手动匹配\(kind == "artist" ? "歌手" : "专辑")").font(.headline)
                        Spacer()
                        Button("完成") { matching = false }
                    }
                    ScrollView {
                        CatalogSourcesView(store: store, kind: kind, id: id) {
                            artistProfile.value = .null
                            refresh = UUID()
                        }
                    }
                }.padding(24).frame(width: 490, height: 390)
            }
            .sheet(isPresented: $bioSheet) {
                NavigationStack {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 16) {
                            Text(title).font(.title.bold())
                            facts
                            if let description = profile["description"].string, !description.isEmpty {
                                Text(description).font(.body).lineSpacing(6).textSelection(.enabled)
                            }
                            if let source = artistProfile.value["provenance"]["description"].string ?? resource.value["provenance"]["description"].string {
                                Text("资料来源 · \(source)").font(.caption).foregroundStyle(.secondary)
                            }
                        }.padding(28).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .toolbar { ToolbarItem(placement: .confirmationAction) { Button("完成") { bioSheet = false } } }
                }.frame(minWidth: 520, minHeight: 420)
            }
            .task(id: "\(store.sessionID):\(path):\(refresh)") {
                let forced = forceRefresh; forceRefresh = false
                async let profileLoad: Void = loadArtistProfile(force: forced)
                if (section == "library" && !forced) || !hasData { _ = await resource.load(path.replacingOccurrences(of: "remote=true", with: "remote=false"), store: store, identity: "\(kind):\(id)") }
                if !Task.isCancelled && (section != "library" || forced) {
                    let target = forced ? path.replacingOccurrences(of: "remote=false", with: "remote=true") : path
                    _ = await resource.load(forced ? target + "&refresh=true" : target, store: store, identity: "\(kind):\(id)")
                }
                await profileLoad
            }
            .task(id: store.artistProfileRevision) {
                let artist = store.updatedArtist
                guard kind == "artist", !artist.isEmpty, artist == id || artist == resource.value["id"].string else { return }
                await loadArtistProfile(force: false, cached: true)
            }
    }
    private func loadArtistProfile(force: Bool, cached: Bool = false) async {
        guard kind == "artist", force || cached || artistProfile.value == .null else { return }
        let path = "/library/catalog/artist/\(id.pathComponentEncoded)/sources"
        let query = force ? "?refresh=true" : cached ? "?cached=true" : ""
        await artistProfile.load(path + query, store: store, identity: id, snapshot: path)
    }
    private var scopeButtons: some View {
        HStack(spacing: 10) {
            sectionButton("全部曲目", "all")
            if kind == "artist" { sectionButton("专辑", "albums") }
            sectionButton("本地曲库 · \(resource.value["local"]["total"].integer)", "library")
        }.fixedSize()
    }
    private var actions: some View {
        HStack(spacing: 12) {
            if section != "albums" {
                CatalogSortPicker(title: remoteSorting ? "平台曲目排序" : "本地曲目排序", value: Binding(get: { remoteSorting ? platformSort : sort }, set: { value in
                    if remoteSorting { platformSort = value; page = 1 }
                    if value != "hot" { sort = value; localPage = 1 }
                }), options: sortOptions, compact: true).frame(width: 175).disabled(resource.loading)
            }
            if resource.loading { ProgressView().controlSize(.small) }
        }.fixedSize()
    }
    private var header: some View {
        VStack(alignment: .leading, spacing: 20) {
            HStack(alignment: .top, spacing: 24) {
                if kind == "artist" && artwork == nil {
                    Image(systemName: "person.fill").font(.system(size: 46)).foregroundStyle(MusicStyle.accent).frame(width: 150, height: 150).background(MusicStyle.accent.opacity(0.09), in: Circle())
                } else { ArtworkView(track: artwork, store: store, radius: kind == "artist" ? 75 : 14).frame(width: 150, height: 150) }
                VStack(alignment: .leading, spacing: 12) {
                    Text(kind == "artist" ? "艺术家" : "专辑").font(.caption.weight(.medium)).foregroundStyle(MusicStyle.accent)
                    Text(title).font(.system(size: 32, weight: .bold)).textSelection(.enabled)
                    if kind == "album", let track = (try? resource.value["anchor"].decode(Track.self))
                        ?? store.catalogAnchor.flatMap({ $0.album == store.albumName ? $0 : nil }) {
                        CatalogTextLink(track: track, store: store, albumCredit: AlbumArtistCredit(track)).font(.callout)
                    }
                    let online = onlineRadioTracks
                    if let source = online.first?.source {
                        Button("启动在线电台", systemImage: "dot.radiowaves.left.and.right") {
                            Task { await store.playList(online, onlineRadio: source) }
                        }.buttonStyle(MusicControlStyle()).disabled(!store.canPlay)
                    } else if let seed = local.first(where: { $0.available != false }) ?? (kind == "album" ? try? resource.value["anchor"].decode(Track.self) : nil) {
                        Button(kind == "artist" ? "启动本地电台" : "启动电台", systemImage: "dot.radiowaves.left.and.right") {
                            Task { await store.startRadio(seed) }
                        }.buttonStyle(MusicControlStyle()).disabled(!store.canPlay || seed.available == false || kind == "artist" && section != "library" && resource.loading)
                    }
                    facts
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            if let description = profile["description"].string, !description.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    Text(description).font(.system(size: 13)).lineSpacing(6).lineLimit(expanded ? nil : 4).textSelection(.enabled)
                    HStack(spacing: 12) {
                        Button(expanded ? "收起简介" : "展开完整简介") { expanded.toggle() }
                            .buttonStyle(MusicControlStyle()).foregroundStyle(MusicStyle.accent).font(.caption)
                        Button("弹窗详阅") { bioSheet = true }
                            .buttonStyle(MusicControlStyle()).foregroundStyle(.secondary).font(.caption)
                    }
                    if let source = resource.value["provenance"]["description"].string { Text("资料来源 · \(source)").font(.caption2).foregroundStyle(.secondary) }
                }.padding(18).frame(maxWidth: .infinity, alignment: .leading).background(.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 14))
            }
        }
    }
    private var facts: some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach([("release_date", "发行"), ("country", "地区"), ("genre", "风格"), ("language", "语言"), ("label", "唱片公司"), ("birthday", "生日"), ("birthplace", "出生地"), ("alias", "别名"), ("company", "公司"), ("foreign_name", "外文名"), ("identity", "身份"), ("instrument", "乐器"), ("enter", "出道"), ("tag", "标签"), ("area", "地区")], id: \.0) { key, label in
                if let value = profile[key].string, !value.isEmpty { Text("\(label) · \(value)").font(.caption).foregroundStyle(.secondary).textSelection(.enabled) }
            }
        }
    }
    private func sectionButton(_ title: String, _ value: String) -> some View {
        Button { section = value } label: { Text(title).font(.system(size: 12, weight: .medium)).padding(.horizontal, 15).padding(.vertical, 9).contentShape(Capsule()).background(section == value ? MusicStyle.accent.opacity(0.18) : .primary.opacity(0.035), in: Capsule()).foregroundStyle(section == value ? MusicStyle.accent : Color.secondary) }.buttonStyle(.plain)
    }
    @ViewBuilder private func platformSection(_ platform: JSONValue) -> some View {
        let tracks = (try? platform["items"].decode([Track].self)) ?? []
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text(platform["name"].string ?? store.sourceName(platform["source"].text)).font(.title3.weight(.semibold))
                if case .number = platform["total"] { Text("\(platform["total"].integer) 首").font(.caption).foregroundStyle(.secondary) }
                Spacer()
            }
            if !platform["notice"].text.isEmpty { Text(platform["notice"].text).font(.caption).foregroundStyle(.secondary) }
            if !tracks.isEmpty {
                SelectableTrackList(tracks: tracks, store: store, startIndex: (max(1, platform["page"].integer) - 1) * 30,
                    showCatalogDetails: true, serverSorted: true, playRow: { track, index in
                        let next = platform["next_page"].integer
                        let continuation: JSONValue? = kind == "artist" && next > 0 ? .object([
                            "artist_id": .string(id), "provider": platform["source"],
                            "next_page": .number(Double(next)), "sort": .string(platformSort),
                        ]) : nil
                        Task { await store.playList(tracks, starting: track.id, at: index, continuation: continuation) }
                    })
            }
            if platform["next_page"].integer > 0 || platform["page"].integer > 1 {
                HStack { Button("上一页") { provider = platform["source"].text; page = max(1, platform["page"].integer - 1) }.disabled(platform["page"].integer <= 1); Text("第 \(max(1, platform["page"].integer)) 页").font(.caption); Button("下一页") { provider = platform["source"].text; page = platform["next_page"].integer }.disabled(platform["next_page"].integer == 0) }.disabled(resource.loading)
            }
        }
    }
}
