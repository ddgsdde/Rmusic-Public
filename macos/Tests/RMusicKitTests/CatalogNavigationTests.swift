import Foundation
import Testing
@testable import RMusicKit
private func catalogTrack(_ source: String? = "music-source", data: JSONValue = .object(["artist_ids": .array([.string("crush"), .string("iu")])])) -> Track {
    Track(id: "music-source:song", title: "Song", artist: "Crush / IU", album: "Album", duration: 100, format: "", sample_rate: 0, bit_depth: 0, source: source, provider_data: data)
}
@MainActor private final class CatalogRuntime: RuntimeTransport {
    var payload: JSONValue = .null
    var artists: [JSONValue] = [.object(["id": .string("a"), "name": .string("Crush")]), .object(["id": .string("b"), "name": .string("IU")])]
    var albumAnchor: Track?
    func call(_ operation: String, _ body: JSONValue) async throws -> JSONValue {
        payload = body
        if body["path"].text.hasPrefix("/library/catalog/album/"), let albumAnchor {
            return .object(["anchor": try .encoded(albumAnchor)])
        }
        return .object(["resolved": .bool(true), "artists": .array(artists)])
    }
    func shutdown() async {}
}
@Test func catalogCreditsRequireProviderEvidence() {
    #expect(catalogTrack().creditNames == ["Crush", "IU"])
    let providerMetadata: JSONValue = .object(["provider_metadata": .object(["matched": .bool(true), "source": .string("music-source"), "track": .object(["artist": .string("Crush / IU")]), "artists": .array([.object(["id": .string("crush"), "name": .string("Crush")]), .object(["id": .string("iu"), "name": .string("IU")])])])])
    #expect(catalogTrack(data: providerMetadata).creditNames == ["Crush", "IU"])
    #expect(catalogTrack("local", data: .object([:])).creditNames == ["Crush / IU"])
}
@Test @MainActor func catalogSummaryRetainsAllResolvedPeopleAndSendsTrackIdentity() async throws {
    let runtime = CatalogRuntime(), store = MusicStore(runtime: runtime)
    let links = try await store.catalogReferences(catalogTrack(nil, data: .null), album: false, artistIndex: 0)
    #expect(links.map(\.name) == ["Crush", "IU"])
    #expect(runtime.payload["json"]["track_id"].text == "music-source:song")
    let individual = try await store.catalogReferences(catalogTrack(), album: false, artistIndex: 1)
    #expect(individual.map(\.name) == ["IU"])
    await store.shutdown()
}

@Test @MainActor func catalogNavigationUsesTheSoleResolvedArtistAcrossLocalizedNames() async throws {
    let runtime = CatalogRuntime(), store = MusicStore(runtime: runtime)
    runtime.artists = [.object(["id": .string("sawano"), "name": .string("泽野弘之")])]
    let track = Track(id: "applemusic:31NS", title: "31N-S", artist: "澤野弘之", album: "Sign",
        duration: 262, format: "", sample_rate: 0, bit_depth: 0, source: "applemusic")
    let links = try await store.catalogReferences(track, album: false, artistIndex: 0)
    #expect(links.map(\.id) == ["sawano"])
    await store.shutdown()
}

@Test @MainActor func compilationCreditStaysSeparateFromTheTracksPerformer() async throws {
    let runtime = CatalogRuntime(), store = MusicStore(runtime: runtime)
    runtime.artists = [.object(["id": .string("singer"), "name": .string("黄霄雲")])]
    let album = catalogSummary(.object([
        "id": .string("release:fixture:soundtrack"), "track_id": .string("fixture-song"),
        "title": .string("《长月烬明》电视剧原声专辑"), "artist": .string("群星")
    ]))
    let credit = AlbumArtistCredit(album)
    #expect(credit.name == "群星" && !credit.canOpen)
    #expect(try await store.catalogAlbumArtistReferences(album, credit: credit).isEmpty)
    #expect(runtime.payload == .null)

    var song = Track(id: album.id, title: "要不然我们就这样一万年", artist: "黄霄雲", album: album.album,
        duration: 240, format: "alac", sample_rate: 48000, bit_depth: 24, album_artist: "群星", source: "local")
    #expect(AlbumArtistCredit(song).name == "群星")
    #expect(try await store.catalogReferences(song, album: false, artistIndex: 0).map(\.id) == ["singer"])
    song.album_artist = "  various ARTISTS "
    #expect(!AlbumArtistCredit(song).canOpen)
    await store.shutdown()
}

@Test @MainActor func albumArtistLinkRequiresAMatchingCreditFromCore() async throws {
    let runtime = CatalogRuntime(), store = MusicStore(runtime: runtime)
    var track = catalogTrack("local", data: .null)
    track.album_artist = "Original Cast"
    #expect(try await store.catalogAlbumArtistReferences(track, credit: AlbumArtistCredit(track)).isEmpty)

    runtime.albumAnchor = track
    runtime.artists.append(.object(["id": .string("cast"), "name": .string("Original Cast")]))
    let summary = catalogSummary(.object([
        "id": .string("release:fixture:cast"), "title": .string("Album"), "artist": .string("Original Cast")
    ]))
    let links = try await store.catalogAlbumArtistReferences(summary, credit: AlbumArtistCredit(summary, releaseID: summary.id))
    #expect(links.map(\.id) == ["cast"])
    #expect(runtime.payload["json"]["track_id"].text == track.id)
    await store.shutdown()
}

@Test @MainActor func openingAnOnlineArtistUsesCatalogDetailWithoutFetchingLibraryTracks() async {
    let runtime = CatalogRuntime(), store = MusicStore(runtime: runtime)
    store.connected = true
    let id = "artist:music-source:alan"
    await store.openCatalogReference(CatalogReference(id: id, name: "Alan", detail: "music-source"), track: catalogTrack(), album: false)
    #expect(store.artistID == id)
    #expect(store.showLibrary)
    #expect(runtime.payload == .null)
    let path = catalogDetailPath(kind: "artist", id: id, options: ["remote": "true"])
    #expect(path.hasPrefix("/library/catalog/artist/artist%3Amusic%2Dsource%3Aalan?"))
    #expect(URLComponents(string: path)?.queryItems?.contains(URLQueryItem(name: "artist_view", value: "true")) == true)
    await store.shutdown()
}
