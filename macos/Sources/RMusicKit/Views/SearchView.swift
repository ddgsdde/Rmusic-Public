import SwiftUI

enum SearchCategory: String { case all, songs, albums, artists }

struct SearchView: View {
    let store: MusicStore
    @StoredState private var local = ResourceStore()
    @StoredState private var localOnly = true
    private var busy: Bool { localOnly && local.loading }
    @StoredState private var category: SearchCategory = .all
    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 20) {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .center, spacing: 12) {
                        searchHeading
                        Spacer(minLength: 8)
                        searchPickers
                    }
                    VStack(alignment: .leading, spacing: 10) {
                        searchHeading
                        HStack(spacing: 10) { searchPickers; Spacer(minLength: 0) }
                    }
                }
                if !localOnly {
                    OnlineProviderSearch(store: store, providers: store.providerDescriptors, fixedQuery: store.query, category: $category)
                } else {
                    ResourceNotice(resource: local)
                    if !store.query.isEmpty && local.value != .null {
                        SearchResultSections(store: store, value: local.value, query: store.query, category: $category)
                    }
                }
            }.padding(30)
        }
        .task(id: "\(store.sessionID):\(store.query)") {
            local = ResourceStore()
            let term = store.query.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !term.isEmpty else { return }
            do { try await Task.sleep(for: .milliseconds(120)); try Task.checkCancellation() }
            catch { return }
            let resource = local
            await resource.load(apiQuery("/library/search", ["q": term, "storage": "owned"]), store: store)
            if resource.status == 404, !Task.isCancelled {
                await resource.load(apiQuery("/library/tracks", ["q": term, "source": "local", "limit": "100"]), store: store)
            }
        }
    }
    private var searchHeading: some View {
        HStack(spacing: 10) {
            Text(store.query.isEmpty ? "搜索" : "“\(store.query)”")
                .font(.system(size: 28, weight: .semibold, design: .serif))
                .lineLimit(1)
            if busy { ProgressView().controlSize(.small).accessibilityLabel("正在搜索") }
        }
    }
    @ViewBuilder private var searchPickers: some View {
        ThemePicker("分类", selection: $category) {
            Text("综合").tag(SearchCategory.all)
            Text("歌曲").tag(SearchCategory.songs)
            Text("专辑").tag(SearchCategory.albums)
            Text("艺术家").tag(SearchCategory.artists)
        }.pickerStyle(.segmented).labelsHidden().fixedSize(horizontal: true, vertical: false)
        ThemePicker("搜索范围", selection: $localOnly) {
            Text("我的曲库").tag(true)
            Text("在线媒体").tag(false)
        }.pickerStyle(.segmented).labelsHidden().fixedSize(horizontal: true, vertical: false)
    }
}

struct SearchResultSections: View {
    let store: MusicStore
    let value: JSONValue
    let query: String
    @Binding var category: SearchCategory
    var online = false
    @StoredState private var limit = 24

    private var tracks: [Track] { (try? value["items"].decode([Track].self)) ?? [] }
    private var artists: [JSONValue] {
        value["artists"].array.filter { online || category != .artists || $0["relevance"].integer > 0 }
    }
    private var albums: [JSONValue] { value["albums"].array }

    var body: some View {
        let songs = tracks
        let showAll = category == .all
        let count = switch category {
        case .all: songs.count + albums.count + artists.count
        case .songs: songs.count
        case .albums: albums.count
        case .artists: artists.count
        }
        Group {
            if let notice = value["notice"].string { Text(notice).font(.callout).foregroundStyle(.secondary) }
            if count == 0 {
                if showAll { ContentUnavailableView.search(text: query) }
                else { Text(category == .songs ? "没有匹配的歌曲" : category == .albums ? "没有匹配的专辑" : "没有匹配的艺术家").foregroundStyle(.secondary) }
            }
            if showAll && !songs.isEmpty && !online { bestMatch }
            if showAll || category == .artists { catalog(artists, key: .artists, title: "艺术家", count: showAll ? 6 : limit) }
            if showAll || category == .albums { catalog(albums, key: .albums, title: "专辑", count: showAll ? 6 : limit) }
            if (showAll || category == .songs) && !songs.isEmpty {
                heading("歌曲", key: .songs)
                let visible = Array(songs.prefix(showAll ? 8 : limit))
                if online {
                    ProviderTrackList(title: "", tracks: visible, store: store, playbackTracks: songs)
                } else {
                    SelectableTrackList(tracks: visible, store: store, serverSorted: true, playbackTracks: songs)
                }
            }
            if !showAll && limit < count { Button("显示更多") { limit += 24 }.buttonStyle(.bordered) }
        }
        .onChange(of: category) { limit = 24 }
        .onChange(of: query) { limit = 24 }
    }

    @ViewBuilder private var bestMatch: some View {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let artist = artists.first(where: { $0["name"].text.lowercased() == term }), let track = try? artist["track"].decode(Track.self) {
            Button { Task { await store.openCatalogReference(CatalogReference(id: artist["id"].text, name: artist["name"].text, detail: artist["source"].text), track: track, album: false) } } label: {
                HStack(spacing: 18) {
                    if let url = artist["image_url"].string {
                        ArtworkView(track: Track(id: "artist:" + artist["id"].text, title: artist["name"].text, artist: artist["name"].text, album: "", duration: 0, format: "", sample_rate: 0, bit_depth: 0, cover_url: url), store: store, radius: 32).frame(width: 64, height: 64)
                    } else { Image(systemName: "person.crop.circle").font(.system(size: 46, weight: .light)).foregroundStyle(MusicStyle.accent) }
                    VStack(alignment: .leading, spacing: 7) { Text("最相关 · 艺术家").font(.caption).foregroundStyle(.secondary); Text(artist["name"].text).font(.title2.bold()) }
                    Spacer(); Image(systemName: "arrow.up.right").foregroundStyle(.secondary)
                }.padding(24).background(MusicStyle.accent.opacity(0.10), in: RoundedRectangle(cornerRadius: 18))
            }.buttonStyle(.plain)
        } else if let track = tracks.first {
            VStack(alignment: .leading, spacing: 12) { Text("最相关 · 歌曲").font(.headline); MusicTrackRow(track: track, index: 0, store: store) }.padding(16).background(MusicStyle.accent.opacity(0.08), in: RoundedRectangle(cornerRadius: 18))
        }
    }
    private func heading(_ title: String, key: SearchCategory) -> some View {
        HStack { Text(title).font(.title2.bold()); Spacer(); if category == .all { Button("查看全部", systemImage: "arrow.up.right") { category = key }.buttonStyle(MusicControlStyle()).foregroundStyle(.secondary) } }
    }
    @ViewBuilder private func catalog(_ rows: [JSONValue], key: SearchCategory, title: String, count: Int) -> some View {
        if !rows.isEmpty {
            heading(title, key: key)
            if category == .all {
                ScrollView(.horizontal) { LazyHStack(alignment: .top, spacing: 18) {
                    ForEach(Array(rows.prefix(count).enumerated()), id: \.offset) { _, item in SearchCatalogCard(item: item, album: key == .albums, store: store).frame(width: 168) }
                } }.scrollIndicators(.hidden)
            } else {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150, maximum: 220), spacing: 20)], alignment: .leading, spacing: 22) {
                    ForEach(Array(rows.prefix(count).enumerated()), id: \.offset) { _, item in SearchCatalogCard(item: item, album: key == .albums, store: store) }
                }
            }
        }
    }
}
private struct SearchCatalogCard: View {
    let item: JSONValue
    let album: Bool
    let store: MusicStore
    private func albumArtwork(_ track: Track) -> Track {
        var artwork = track
        artwork.cover_url = [item["image_url"].string, item["cover_url"].string, track.cover_url]
            .compactMap { $0 }.first { !$0.isEmpty }
        return artwork
    }
    var body: some View {
        if let track = try? item["track"].decode(Track.self) {
            VStack(alignment: .leading, spacing: 10) {
                Button { Task { await store.openCatalogReference(CatalogReference(id: item["id"].text, name: item[album ? "title" : "name"].text, detail: item["source"].text), track: track, album: album) } } label: {
                    VStack(alignment: .leading, spacing: 12) {
                        if album { Color.clear.aspectRatio(1, contentMode: .fit).overlay { ArtworkView(track: albumArtwork(track), store: store) } }
                        else if let url = item["image_url"].string { Color.clear.aspectRatio(1, contentMode: .fit).overlay { ArtworkView(track: Track(id: "artist:" + item["id"].text, title: item["name"].text, artist: item["name"].text, album: "", duration: 0, format: "", sample_rate: 0, bit_depth: 0, cover_url: url), store: store, radius: 100) } }
                        else { Image(systemName: "person.fill").font(.system(size: 46, weight: .light)).foregroundStyle(MusicStyle.accent.opacity(0.8)).frame(maxWidth: .infinity).aspectRatio(1, contentMode: .fit).background(MusicStyle.accent.opacity(0.09), in: Circle()).padding(12) }
                        Text(item[album ? "title" : "name"].text).font(.headline).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
                    }
                }.buttonStyle(MusicButtonStyle())
                if album {
                    CatalogTextLink(track: track, store: store, albumCredit: AlbumArtistCredit(track))
                        .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Text(store.sourceName(item["source"].text)).font(.caption2).foregroundStyle(.tertiary)
            }.padding(14).background(Color.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 18))
        }
    }
}
