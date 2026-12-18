import SwiftUI

func onlineMediaProviders(_ items: [JSONValue]) -> [JSONValue] {
    let supported = Set(["search", "recommendations", "public_recommendations_v1", "resolve", "playlists", "browse_tracks_v1"])
    return items.filter { item in
        item["enabled"].boolean && item["kind"].text != "extension" && item["authenticated"] != .bool(false)
            && item["capabilities"].array.contains { supported.contains($0.text) }
    }
}

struct ProviderPlaylistShelf: View {
    let store: MusicStore
    let items: [JSONValue]
    let open: (JSONValue) -> Void

    var body: some View {
        ScrollView(.horizontal) {
            LazyHStack(alignment: .top, spacing: 16) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, playlist in
                    Button { open(playlist) } label: {
                        VStack(alignment: .leading, spacing: 7) {
                            ArtworkView(track: catalogSummary(playlist), store: store).frame(width: 142, height: 142)
                            Text(playlist["name"].text).font(.headline).lineLimit(2)
                            if playlist["track_count_known"] != .bool(false), case .number = playlist["track_count"] {
                                Text("\(playlist["track_count"].integer) 首歌曲").font(.caption).foregroundStyle(.secondary)
                            }
                        }.frame(width: 142, alignment: .leading)
                    }.buttonStyle(.plain)
                }
            }
        }.scrollIndicators(.hidden)
    }
}

/// All sources use the same availability and cache contracts.
struct ProviderTrackList: View {
    var title: String
    let tracks: [Track]
    let store: MusicStore
    var playbackTracks: [Track]? = nil
    @StoredState private var availability = JSONValue.null
    @StoredState private var action = WorkflowAction()

    var body: some View {
        if !tracks.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                if !title.isEmpty { Text(title).font(.title2.bold()) }
                WorkflowNotice(action: action)
                trackList
            }
            .task(id: "\(store.sessionID):\(tracks.map(\.id).joined(separator: "|"))") { await refresh() }
            .onDisappear { action.cancel() }
        }
    }

    private var trackList: SelectableTrackList {
        var list = SelectableTrackList(tracks: tracks, store: store, serverSorted: true)
        list.playbackTracks = playbackTracks
        list.storage = availability
        if store.user["role"].text != "external" {
            list.cacheOne = { track in cache(track) }
        }
        return list
    }

    private func refresh() async {
        let ids = Array(tracks.prefix(200)).map { JSONValue.string($0.id) }
        guard let value = try? await store.api("/library/availability", method: "POST", body: .object(["track_ids": .array(ids)])),
              !Task.isCancelled else { return }
        availability = value["items"]
    }
    private func cache(_ track: Track) {
        let path = "/library/tracks/\(track.id.pathComponentEncoded)/cache"
        action.run(store: store, operation: {
            _ = try await store.api(path, method: "POST", body: .object([:]))
            for _ in 0..<15 {
                try await Task.sleep(for: .seconds(2))
                let value = try await store.api(path)
                if ["ready", "failed", "unable", "cancelled", "paused"].contains(value["status"].text) { break }
            }
            return .null
        }) { _ in Task { await refresh() } }
    }
}

struct OnlineProviderSearch: View {
    let store: MusicStore
    let providers: [JSONValue]
    var fixedQuery: String? = nil
    var category: Binding<SearchCategory>? = nil
    var openPlaylist: ((String, JSONValue) -> Void)? = nil
    @StoredState private var search = ResourceStore()
    @StoredState private var playlists = ResourceStore()
    @StoredState private var selected = ""
    @StoredState private var query = ""
    @StoredState private var page = 1

    private var searchable: [JSONValue] {
        let eligible = onlineMediaProviders(providers)
        return fixedQuery == nil ? eligible : eligible.filter { $0["capabilities"].array.contains(.string("search")) }
    }
    private var descriptor: JSONValue? {
        searchable.first { $0["id"].text == selected } ?? searchable.first
    }
    private var activeTargetID: String {
        if fixedQuery != nil && searchable.count > 1 && (selected.isEmpty || selected == "all") { return "all" }
        return descriptor?["id"].text ?? ""
    }

    var body: some View {
        if let descriptor {
            let targetID = activeTargetID
            let isCombined = targetID == "all"
            let path = "/providers/\(descriptor["id"].text.pathComponentEncoded)"
            let term = (fixedQuery ?? query).trimmingCharacters(in: .whitespacesAndNewlines)
            let results = (try? search.value["items"].decode([Track].self)) ?? []
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Picker("音源", selection: Binding(get: { targetID }, set: { selected = $0; page = 1 })) {
                        if fixedQuery != nil && searchable.count > 1 {
                            Text("全部在线音源").tag("all")
                        }
                        ForEach(Array(searchable.enumerated()), id: \.offset) { _, plugin in
                            Text(plugin["name"].text).tag(plugin["id"].text)
                        }
                    }.frame(maxWidth: 240)
                    if fixedQuery == nil, descriptor["capabilities"].array.contains(.string("search")) {
                        TextField("搜索此音源", text: $query)
                    }
                }
                if !term.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        if search.loading && results.isEmpty {
                            HStack(spacing: 8) {
                                ProgressView().controlSize(.small)
                                Text("正在搜索\(isCombined ? "全部在线音源" : descriptor["name"].text)…")
                                    .font(.callout)
                                    .foregroundStyle(.secondary)
                            }
                            .padding(.vertical, 12)
                        }
                        ResourceNotice(resource: search)
                        if let category, search.value != .null {
                            SearchResultSections(store: store, value: search.value, query: term, category: category, online: true)
                                .id(targetID)
                        } else if !results.isEmpty {
                            ProviderTrackList(title: "搜索结果", tracks: results, store: store)
                        } else if !search.loading && search.error == nil {
                            ContentUnavailableView.search(text: term)
                        }
                    }
                    .task(id: "\(store.sessionID):\(targetID):\(term)") {
                        search = ResourceStore()
                        try? await Task.sleep(for: .milliseconds(220))
                        guard !Task.isCancelled else { return }
                        var parameters = ["q": term]
                        let searchPath: String
                        if category != nil {
                            parameters["online_only"] = "true"
                            if !isCombined { parameters["provider"] = targetID }
                            searchPath = apiQuery("/search", parameters)
                        } else {
                            searchPath = apiQuery(path + "/search", parameters)
                        }
                        await search.load(searchPath, store: store, identity: targetID)
                    }
                } else if let openPlaylist, descriptor["capabilities"].array.contains(.string("playlists")), store.user["role"].text != "external" {
                    let providerID = descriptor["id"].text
                    DisclosureGroup("平台歌单") {
                        ResourceNotice(resource: playlists)
                        ProviderPlaylistShelf(store: store, items: playlists.value["items"].array) { openPlaylist(providerID, $0) }
                        HStack {
                            Button("上一页") { page -= 1 }.disabled(page <= 1)
                            Button("下一页") { page += 1 }.disabled(playlists.value["next_page"].integer <= page)
                        }
                    }.task(id: "\(store.sessionID):\(providerID):\(page)") {
                        await playlists.load(apiQuery(path + "/playlists", ["page": String(page)]), store: store, identity: providerID)
                    }
                }
            }
        } else if fixedQuery != nil {
            Text("没有启用可搜索的在线音源。").foregroundStyle(.secondary)
        }
    }
}
