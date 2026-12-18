import SwiftUI

/// Discography pages are loaded only while the artist's album tab is visible.
struct ArtistAlbumsView: View {
    let store: MusicStore
    let artistID: String
    let anchor: Track
    @StoredState private var resource = ResourceStore()
    @StoredState private var sort = "default"
    @StoredState private var localSort = "added"
    @StoredState private var page = 1
    @StoredState private var localPage = 1
    @StoredState private var provider = ""
    @StoredState private var revision = UUID()
    @StoredState private var refresh = false
    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            FeatureHeader(title: "专辑", loading: resource.loading) { refresh = true; revision = UUID() }
            ResourceNotice(resource: resource)
            let platforms = resource.value["platforms"].array
            ForEach(Array(platforms.enumerated()), id: \.offset) { _, platform in
                albumSection(platform, title: store.sourceName(platform["source"].text), source: platform["source"].text)
            }
            let local = resource.value["local"]
            if local["total"].integer > 0 {
                DisclosureGroup("已收录专辑 · \(local["total"].integer) 张") { albumSection(local, title: "已收录专辑", source: "local").padding(.top, 16) }
            }
            if !resource.loading && resource.error == nil && platforms.allSatisfy({ $0["items"].array.isEmpty }) && local["items"].array.isEmpty {
                Text("暂无可确认的专辑").foregroundStyle(.secondary)
            }
        }.task(id: "\(store.sessionID):\(artistID):\(provider):\(page):\(localPage):\(revision):\(sort):\(localSort)") {
            let force = refresh; refresh = false
            await resource.load(apiQuery("/library/catalog/artist/\(artistID.pathComponentEncoded)/albums", [
                "artist_view": "true", "page": String(page), "local_page": String(localPage),
                "provider": provider, "refresh": String(force), "sort": sort, "local_sort": localSort
            ]), store: store, identity: artistID)
        }
    }
    private func albumSection(_ value: JSONValue, title: String, source: String) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text(title).font(.title3.weight(.semibold))
                Spacer()
                if source == "local" {
                    CatalogSortPicker(title: "本地专辑排序", value: Binding(get: { localSort }, set: { localSort = $0; localPage = 1 }),
                        options: ["added","title","title_desc","release_new","release_old","plays"])
                } else {
                    let options = value["sorts"].array.map(\.text)
                    if options.count > 1 {
                        CatalogSortPicker(title: "平台专辑排序", value: Binding(get: { options.contains(sort) ? sort : "default" }, set: { sort = $0; page = 1; provider = source }), options: options)
                    }
                }
                if value["total"].number > 0 { Text("\(value["total"].integer) 张").font(.caption).foregroundStyle(.secondary) }
            }

            if let notice = value["notice"].string { Text(notice).font(.callout).foregroundStyle(.secondary) }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 146, maximum: 210), spacing: 22)], alignment: .leading, spacing: 24) {
                ForEach(Array(value["items"].array.enumerated()), id: \.offset) { _, album in
                    Button { Task { await store.openCatalogReference(CatalogReference(id: album["id"].text, name: album["title"].text, detail: album["source"].text), track: anchor, album: true) } } label: {
                        VStack(alignment: .leading, spacing: 9) {
                            ArtworkView(track: picture(album), store: store, radius: 12).aspectRatio(1, contentMode: .fit)
                            Text(album["title"].text).font(.system(size: 13, weight: .semibold)).lineLimit(2).frame(height: 34, alignment: .topLeading)
                            HStack { Text(album["release_date"].text); NewMusicBadge(date: album["release_date"].text, album: true) }.font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                    }.buttonStyle(.plain).help("打开专辑 \(album["title"].text)")
                }
            }
            let current = max(1, value["page"].integer)
            if current > 1 || value["next_page"].integer > 0 {
                HStack {
                    Button("上一页") { changePage(current - 1, source: source) }.disabled(current == 1)
                    Spacer(); Text("第 \(current) 页").font(.caption); Spacer()
                    Button("下一页") { changePage(value["next_page"].integer, source: source) }.disabled(value["next_page"].integer == 0)
                }.disabled(resource.loading)
            }
        }
    }
    private func changePage(_ target: Int, source: String) {
        if source == "local" { localPage = target }
        else { provider = source; page = target }
    }
    private func picture(_ album: JSONValue) -> Track {
        var result = anchor; result.cover_url = album["cover_url"].string
        return result
    }
}
