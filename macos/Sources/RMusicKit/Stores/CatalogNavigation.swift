import Foundation

struct CatalogReference: Identifiable { let id: String; let name: String; let detail: String }
struct AlbumArtistCredit {
    let name: String
    let releaseID: String?

    init(_ track: Track, releaseID: String? = nil) {
        let credit = track.album_artist?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        name = credit.isEmpty ? track.artist.trimmingCharacters(in: .whitespacesAndNewlines) : credit
        self.releaseID = releaseID
    }

    var canOpen: Bool {
        !name.isEmpty && !["群星", "Various Artists", "V.A.", "ヴァリアス・アーティスト", "オムニバス", "未知艺术家", "Unknown Artist"].contains(where: matches)
    }

    func matches(_ candidate: String) -> Bool {
        name.compare(candidate.trimmingCharacters(in: .whitespacesAndNewlines), options: [.caseInsensitive, .widthInsensitive]) == .orderedSame
    }
}
struct CatalogBackEntry {
    let albumID: String?
    let albumName: String?
    let artistID: String?
    let artistName: String?
    let anchor: Track?
    let trackDetail: Track?
    let page: Int
}

func catalogDetailPath(kind: String, id: String, options: [String: String]) -> String {
    var query = options
    query[kind == "artist" ? "artist_view" : "owned_only"] = "true"
    return apiQuery("/library/catalog/\(kind)/\(id.pathComponentEncoded)", query)
}

extension MusicStore {
    func catalogAlbumArtistReferences(_ track: Track, credit: AlbumArtistCredit) async throws -> [CatalogReference] {
        guard credit.canOpen else { return [] }
        let anchor: Track
        if let releaseID = credit.releaseID {
            let detail = try await api(catalogDetailPath(kind: "album", id: releaseID, options: ["remote": "false"]))
            guard let representative = try? detail["anchor"].decode(Track.self) else { return [] }
            try Task.checkCancellation()
            anchor = representative
        } else { anchor = track }
        let links = try await api("/library/links", method: "POST", body: .object([
            "track_id": .string(anchor.id), "artist": .string(anchor.artist), "album": .string(anchor.album),
            "album_artist": .string(credit.name), "source": .string(anchor.source ?? ""),
            "provider_data": anchor.provider_data ?? .object([:])
        ]))
        guard links["resolved"].boolean else { return [] }
        return links["artists"].array.compactMap { value in
            guard let id = value["id"].string, let name = value["name"].string, credit.matches(name) else { return nil }
            return CatalogReference(id: id, name: name, detail: anchor.source ?? "")
        }
    }
    func catalogArtistReferences(_ track: Track) async throws -> [CatalogReference] {
        let links = try await api("/library/links", method: "POST", body: .object(["resolve_credits": .bool(true), "track_id": .string(track.id), "artist": .string(track.artist), "album": .string(track.album), "source": .string(track.source ?? ""), "provider_data": track.provider_data ?? .object([:])]))
        return links["artists"].array.compactMap { value in guard let id = value["id"].string else { return nil }; return CatalogReference(id: id, name: value["name"].text, detail: track.source ?? "") }
    }
    func catalogReferences(_ track: Track, album: Bool, artistIndex: Int) async throws -> [CatalogReference] {
        let artist = track.creditNames
        guard album || artist.indices.contains(artistIndex) else { return [] }
        let links = try await api("/library/links", method: "POST", body: .object([
            "resolve_credits": .bool(!album), "track_id": .string(track.id), "artist": .string(track.artist), "album": .string(track.album),
            "album_artist": .string(track.album_artist ?? track.artist), "source": .string(track.source ?? ""),
            "provider_data": track.provider_data ?? .object([:])
        ]))
        if !links["resolved"].boolean {
            let name = album ? track.album : artist[artistIndex]
            let page = try await api(apiQuery("/library/\(album ? "albums" : "artists")", ["q": name, "limit": "200"]))
            return page["items"].array.filter { item in
                album ? item["title"].text == name && (track.album_artist == nil || item["artist"].string == track.album_artist) : item["name"].text == name
            }.map { CatalogReference(id: $0["id"].text, name: $0[album ? "title" : "name"].text, detail: $0["artist"].string ?? $0["source"].string ?? String($0["id"].text.prefix(8))) }
        }
        let credits = links["artists"].array
        let entries = album ? [links["album"]] : artist.count == 1 ? credits : credits.filter { $0["name"].text == artist[artistIndex] }
        return entries.compactMap { value in guard let id = value["id"].string else { return nil }; return CatalogReference(id: id, name: value[album ? "title" : "name"].text, detail: track.source ?? "") }
    }
    func openCatalogReference(_ reference: CatalogReference, track: Track, album: Bool) async {
        if (album ? albumID : artistID) != reference.id {
            rememberCatalogOrigin()
        }
        if album { albumID = reference.id; albumName = reference.name; artistID = nil; artistName = nil }
        else { artistID = reference.id; artistName = reference.name; albumID = nil; albumName = nil }
        page = 0; catalogAnchor = track; libraryQueryOverride = ""
        detailTrack = nil; showLibrary = true
    }

    func rememberCatalogOrigin() {
        catalogBackStack.append(CatalogBackEntry(albumID: albumID, albumName: albumName,
            artistID: artistID, artistName: artistName, anchor: catalogAnchor,
            trackDetail: detailTrack, page: page))
    }

    func dismissCatalog() {
        catalogBackStack.removeAll()
        albumID = nil; albumName = nil; artistID = nil; artistName = nil
        catalogAnchor = nil; libraryQueryOverride = nil
    }

    func closeAlbum() async {
        guard let origin = catalogBackStack.popLast() else { dismissCatalog(); return }
        albumID = origin.albumID; albumName = origin.albumName
        artistID = origin.artistID; artistName = origin.artistName
        catalogAnchor = origin.anchor; detailTrack = origin.trackDetail
        page = origin.page
        libraryQueryOverride = albumID != nil || artistID != nil ? "" : nil
        if albumID == nil && artistID == nil { await perform { try await loadLibrary() } }
    }
}
