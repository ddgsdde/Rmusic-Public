import SwiftUI

struct DiscoverView: View {
    let store: MusicStore
    @StoredState private var platform = ResourceStore()
    @StoredState private var platformRefresh = 0
    @StoredState private var providerPlaylist: JSONValue?
    @StoredState private var provider = ""

    var body: some View {
        if let providerPlaylist {
            ProviderLibraryView(store: store, providerID: provider, playlist: providerPlaylist) { self.providerPlaylist = nil }
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 22) {
                    FeatureHeader(title: "在线媒体", loading: platform.loading) { platformRefresh += 1 }
                    ResourceNotice(resource: platform)
                    let eligible = onlineMediaProviders(platform.value["items"].array)
                    OnlineProviderSearch(store: store, providers: eligible) { id, playlist in
                        provider = id
                        providerPlaylist = playlist
                    }
                    let capability = store.user["role"].text == "external" ? "public_recommendations_v1" : "recommendations"
                    let entries = eligible.filter { $0["capabilities"].array.contains(.string(capability)) }
                    if eligible.isEmpty && !platform.loading {
                        Text("暂无已登录的流媒体平台。").foregroundStyle(.secondary)
                    }
                    ForEach(Array(entries.enumerated()), id: \.offset) { _, item in
                        ProviderRecommendationPanel(store: store, descriptor: item, refreshID: platformRefresh) { section, list in
                            provider = section["source"].text
                            providerPlaylist = list
                        }.id(platformKey(item))
                    }
                }.padding(30)
            }.task(id: "\(store.sessionID):\(store.providerRevision):\(platformRefresh)") {
                await platform.load("/plugins", store: store)
            }
        }
    }
}

private func recommendationTracks(_ value: JSONValue) -> [Track] { (try? value.decode([Track].self)) ?? [] }

private func platformKey(_ item: JSONValue) -> String {
    "/platform-recommendations/" + ["id", "version", "account_context"].map { item[$0].text.pathComponentEncoded }.joined(separator: "/")
}
private func platformURL(_ item: JSONValue, page: Int, refresh: Bool, cached: Bool) -> String {
    "/providers/\(item["id"].text.pathComponentEncoded)/recommendations?page=\(page)&refresh=\(refresh)&cached=\(cached)"
}

private struct ProviderRecommendationPanel: View {
    let store: MusicStore
    let descriptor: JSONValue
    let refreshID: Int
    let open: (JSONValue, JSONValue) -> Void
    @StoredState private var expanded = true
    @StoredState private var resource = ResourceStore()
    @StoredState private var sections = [JSONValue]()
    @State private var lastRefresh = 0
    private var firstPage: JSONValue {
        store.pageSnapshots.value(platformKey(descriptor) + "/1", owner: store.sessionID) ?? .null
    }

    var body: some View {
        DisclosureGroup(descriptor["name"].text, isExpanded: $expanded) {
            VStack(alignment: .leading, spacing: 16) {
                ResourceNotice(resource: resource)
                if resource.loading && sections.isEmpty && firstPage == .null {
                    HStack(spacing: 16) {
                        ForEach(0..<5, id: \.self) { _ in
                            RoundedRectangle(cornerRadius: 13).fill(.secondary.opacity(0.10)).aspectRatio(1, contentMode: .fit)
                        }
                    }.accessibilityLabel("正在读取推荐")
                }
                if let notice = resource.value["notice"].string { Text(notice).font(.caption).foregroundStyle(.secondary) }
                ForEach(Array((sections.isEmpty ? firstPage["sections"].array : sections).enumerated()), id: \.offset) { _, section in
                    if section["kind"].text == "albums" {
                        Text(section["title"].text).font(.title2.bold())
                        ScrollView(.horizontal) {
                            LazyHStack(spacing: 16) {
                                ForEach(recommendationTracks(section["items"])) { track in
                                    Button { Task { await store.openAlbum(track) } } label: {
                                        VStack(alignment: .leading) {
                                            ArtworkView(track: track, store: store).frame(width: 142, height: 142)
                                            Text(track.album).lineLimit(1)
                                        }.frame(width: 142)
                                    }.buttonStyle(.plain)
                                }
                            }
                        }.scrollIndicators(.hidden)
                    } else {
                        ProviderTrackList(title: section["title"].text, tracks: recommendationTracks(section["items"]), store: store)
                    }
                    if !section["playlists"].array.isEmpty {
                        Text(section["title"].text).font(.title2.bold())
                        ProviderPlaylistShelf(store: store, items: section["playlists"].array) { open(section, $0) }
                    }
                }
                let page = (resource.value == .null ? firstPage : resource.value)["next_page"].integer
                if page > 0 {
                    Button("加载更多") { Task { await load(page, refresh: false) } }.disabled(resource.loading)
                }
            }.padding(.top, 12)
        }.task(id: "\(store.sessionID):\(descriptor["account_context"].text):\(descriptor["version"].text):\(refreshID):\(expanded)") {
            guard expanded else { return }
            let snapshots = descriptor["capabilities"].array.contains(.string("recommendation_snapshot_v1")) && store.user["role"].text != "external"
            let force = lastRefresh != refreshID
            lastRefresh = refreshID
            if !force, let saved = store.pageSnapshots.value(platformKey(descriptor) + "/1", owner: store.sessionID, maxAge: 30),
               saved["refresh_due"] != .bool(true), saved["notice"] == .null { return }
            await load(1, refresh: force, cached: snapshots && !force)
            if snapshots && !force && !Task.isCancelled && resource.value["cached"].boolean && resource.value["refresh_due"] != .bool(false) {
                await load(1, refresh: true)
            }
        }
    }

    private func load(_ page: Int, refresh: Bool, cached: Bool = false) async {
        let url = platformURL(descriptor, page: page, refresh: refresh, cached: cached)
        let key = platformKey(descriptor) + "/\(page)"
        if await resource.load(url, store: store, identity: key, snapshot: key), !Task.isCancelled {
            let next = resource.value["sections"].array
            let updated = page == 1 ? next : (sections.isEmpty ? firstPage["sections"].array : sections) + next
            if sections != updated { sections = updated }
        }
    }
}

struct TrackRail: View {
    let tracks: [Track]
    let store: MusicStore
    var body: some View {
        ScrollView(.horizontal) {
            LazyHStack(alignment: .top, spacing: 20) {
                ForEach(tracks.prefix(12)) { track in
                    VStack(alignment: .leading, spacing: 10) {
                        Button { Task { await store.playList(tracks, starting: track.id) } } label: { ArtworkView(track: track, store: store).frame(width: 155, height: 155).overlay(alignment: .bottomTrailing) { Image(systemName: "play.fill").padding(10).background(.regularMaterial, in: Circle()).padding(8) } }.buttonStyle(MusicButtonStyle()).disabled(!store.canPlay)
                        Button { store.detailTrack = track } label: { Text(track.title).font(.headline).lineLimit(2) }.buttonStyle(.plain)
                        CatalogTextLink(track: track, store: store).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }.frame(width: 155).contextMenu { TrackActions(track: track, store: store) }
                }
            }.padding(.vertical, 6)
        }.scrollIndicators(.hidden)
    }
}
