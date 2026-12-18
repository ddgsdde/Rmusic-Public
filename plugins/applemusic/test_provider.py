import asyncio
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from io import BytesIO
from itertools import product
from pathlib import Path
from struct import pack
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import Request, urlopen
from unittest.mock import patch

import provider
from assets import PrefetchDeferred, probe
from loudness import track_loudness


SONG = {
    "id": "123", "type": "songs",
    "attributes": {"name": "隔离曲目", "artistName": "测试艺术家", "albumName": "测试专辑",
                   "durationInMillis": 1500, "isrc": "US-QA1-26-12345", "audioTraits": ["hi-res-lossless"]},
    "relationships": {
        "albums": {"data": [{"id": "234", "attributes": {"upc": "036000291452"}}]},
        "artists": {"data": [{"id": "345", "attributes": {"name": "测试艺术家"}}]},
    },
}

def mp4_box(name, data):
    return pack(">I4s", len(data) + 8, name) + data


class OriginalLoudnessTests(unittest.TestCase):
    def test_reads_only_track_metadata_without_reading_media_payload(self):
        tlou = bytes.fromhex("0100000001000000286283230501b72303c41304ca1305c713063000")
        measured = mp4_box(b"tlou", tlou)
        album = mp4_box(b"alou", tlou.replace(b"\x01\xb7\x23", b"\x01\xc0\x23"))
        media = mp4_box(b"mdat", b" " * 4096)
        metadata = mp4_box(b"moov", mp4_box(b"trak",
            mp4_box(b"udta", mp4_box(b"ludt", album + measured))))

        class HeaderOnly(BytesIO):
            def read(self, size=-1):
                self_pos = self.tell()
                assert size >= 0 and (self_pos >= len(media) or self_pos + size <= 8)
                return super().read(size)

        self.assertEqual(track_loudness(HeaderOnly(media + metadata), len(media + metadata)), -12.0)
        self.assertIsNone(track_loudness(BytesIO(metadata[:-1]), len(metadata)))
        no_track = metadata.replace(b"tlou", b"free")
        self.assertIsNone(track_loudness(BytesIO(no_track), len(no_track)))


class WrapperReadRetryTests(unittest.IsolatedAsyncioTestCase):
    async def test_read_retries_only_transient_failures_and_at_most_once(self):
        from unittest.mock import AsyncMock

        from gamdl.api.exceptions import GamdlApiResponseError

        for status, fails_twice in product((401, 403, 404, 429, 500, 502, 503, 504), (False, True)):
            with self.subTest(status=status, fails_twice=fails_twice):
                failure = GamdlApiResponseError("fixture", service="wrapper", status_code=status)
                request = AsyncMock(side_effect=(failure, failure if fails_twice else "ready"))
                transient = status >= 500
                with patch.object(provider.asyncio, "sleep", new_callable=AsyncMock) as backoff:
                    if transient and not fails_twice:
                        self.assertEqual(await provider.retry_media_read(request, "track"), "ready")
                    else:
                        with self.assertRaises(GamdlApiResponseError) as result:
                            await provider.retry_media_read(request, "track")
                        self.assertEqual(result.exception.status_code, status)
                self.assertEqual(request.await_count, 1 + transient)
                self.assertTrue(all(call.args == ("track",) for call in request.await_args_list))
                self.assertEqual(backoff.await_count, int(transient))


class AliasStorageTests(unittest.TestCase):
    def test_catalog_and_interactive_workers_merge_saved_aliases(self):
        with tempfile.TemporaryDirectory() as data:
            path = Path(data) / "artist-aliases.json"
            catalog = provider.ArtistAliases(path)
            interactive = provider.ArtistAliases(path)
            catalog.remember("us", "1", ["1", "2"])
            interactive.remember("us", "3", ["4", "3"])
            catalog.refresh()
            self.assertEqual(catalog.group("us", "2"), ("1", ["1", "2"]))
            self.assertEqual(catalog.group("us", "4"), ("3", ["4", "3"]))


class FakeSession:
    context = "test-account"
    storefront = "us"

    def __init__(self, sound):
        self.api = self
        self.sound = sound
        self.downloads = 0
        self.download_slots = provider.DownloadSlots()
        self.appended = []

    async def get_song(self, *_args, **_kwargs):
        return {"data": [SONG]}

    async def get_library_playlists(self, *_args, **_kwargs):
        return {"data": [{"id": "p.123", "attributes": {"name": "隔离歌单", "canEdit": True}}], "next": "page"}

    async def get_library_playlist(self, identifier, **_kwargs):
        return {"data": [{"id": identifier, "attributes": {"name": "隔离歌单", "canEdit": True}}]}

    async def get_album(self, identifier):
        return {"data": [{"id": identifier, "type": "albums", "attributes": {
            "name": "测试专辑", "upc": "036000291452", "trackCount": 1,
        }}]}

    async def append_playlist(self, _identifier, ids):
        self.appended.extend(ids)

    async def get_extended_api_data(self, url):
        editorial = {"id": "pl.fixture", "type": "playlists", "attributes": {"name": "推荐歌单"}}
        if "/search?" in url:
            return {"results": {"songs": {"data": [SONG]}}}
        if url.endswith("/artists/345"):
            return {"data": [{"id": "345", "type": "artists", "attributes": {
                "artwork": {"url": "https://is1-ssl.mzstatic.com/artist/{w}x{h}.jpg"},
                "editorialNotes": {"standard": "<b>简介</b><br/>第二行"},
            }}]}
        if "/charts?" in url:
            return {"results": {"songs": [{"data": [SONG]}], "playlists": [{"data": [editorial]}]}}
        if "/recommendations?" in url:
            return {"data": [{"relationships": {"contents": {"data": [editorial]}}}]}
        if "/artists/345/albums?" in url:
            return await self.get_album("234")
        if "/catalog/" in url:
            return {"data": [SONG]}
        if "offset=0" in url:
            return {"data": [SONG, *[dict(SONG, id=identifier) for identifier in self.appended]]}
        assert "offset=25" in url
        return {"data": [{"id": "i.456", "type": "library-songs", "relationships": {
            "catalog": {"data": [SONG]}
        }}, {"id": "i.local-upload", "type": "library-songs", "attributes": {"name": "Unavailable"}}]}

    async def download(self, _selected, path):
        self.downloads += 1
        await asyncio.sleep(0.05)
        shutil.copyfile(self.sound, path)

    async def close(self):
        return

    async def authenticated(self):
        return True

    async def audio_options(self, _identifier):
        option = {"id": "alac-hires", "label": "24 bit / 96 kHz", "sample_rate": 96000, "bit_depth": 24}
        return None, [option], option

    async def rendition(self, identifier, quality, _catalog_quality=None):
        _, options, best = await self.audio_options(identifier)
        audio = best if quality in {"alac", "alac-hires"} else next((item for item in options if item["id"] == quality), None)
        if audio is None:
            raise provider.ProviderError("quality_unavailable", "Unavailable")
        return provider.SelectedRendition(0, None, None, dict(audio, quality=audio["id"]))


def get(url, headers=None):
    with urlopen(Request(url, headers=headers or {}), timeout=8) as response:
        return response.status, response.headers, response.read()


class ConnectorTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.source = self.root / "sample.m4a"
        await asyncio.to_thread(subprocess.run, [
            os.environ.get("RMUSIC_FFMPEG") or "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
            "sine=frequency=440:sample_rate=96000:duration=0.2", "-sample_fmt", "s32p",
            "-c:a", "alac", str(self.source),
        ], check=True)
        self.session = FakeSession(self.source)

        async def connect(address):
            if address != "http://127.0.0.1:8080":
                raise provider.ProviderError("authentication_required", "Wrapper 未登录")
            return self.session

        self.connector = provider.Connector(self.root / "state", connect)
        self.addAsyncCleanup(self.connector.close)
        await self.connector.login_start({"credentials": {"address": "http://127.0.0.1:8080"}})

    async def test_catalog_and_playlists_do_not_prepare_media(self):
        item = (await self.connector.search({"query": "隔离"}))["items"][0]
        self.assertEqual((item["id"], item["source"]), ("applemusic:123", "applemusic"))
        self.assertEqual(item["provider_data"]["identifiers"],
                         {"isrc": "USQA12612345", "barcode": "036000291452"})
        self.assertEqual(item["provider_data"]["artist_credits"], [{"id": "345", "name": "测试艺术家"}])
        playlist = await self.connector.playlists({})
        self.assertEqual(playlist["next_page"], 2)
        songs = await self.connector.playlist_tracks({"playlist_id": "p.123", "page": 2})
        self.assertEqual([song["id"] for song in songs["items"]], ["applemusic:123"])
        result = await self.connector.resolve({"track_id": "applemusic:123"})
        self.assertFalse(result["verified"])
        self.assertEqual((result["sample_rate"], result["bit_depth"]), (96000, 24))
        qualities = await self.connector.qualities({"track_id": "applemusic:123"})
        self.assertEqual(qualities["default_quality"], "alac-hires")
        self.assertEqual(qualities["items"][0]["sample_rate"], 96000)
        self.assertEqual(self.session.downloads, 0)
        self.assertFalse(self.connector.staging.exists())

    async def test_playlist_reports_only_a_complete_first_page_as_an_exact_total(self):
        from unittest.mock import AsyncMock

        rows = [dict(SONG, id=str(i)) for i in range(1, 31)]
        request = AsyncMock(side_effect=[
            {"data": rows[:25], "next": "/fixture?offset=25"},
            {"data": rows[25:]},
            {"data": rows[25:]},
        ])
        with patch.object(self.session, "get_extended_api_data", request):
            first = await self.connector.playlist_tracks({"playlist_id": "pl.fixture"})
            second = await self.connector.playlist_tracks({"playlist_id": "pl.fixture", "page": 2})
            single = await self.connector.playlist_tracks({"playlist_id": "pl.short"})
        self.assertEqual((first["next_page"], first["total"], first["total_known"]), (2, 25, False))
        self.assertEqual((second["next_page"], second["total"], second["total_known"]), (None, 30, False))
        self.assertEqual((single["next_page"], single["total"], single["total_known"]), (None, 5, True))

    async def test_concurrent_ranges_reuse_exact_alac_and_etag(self):
        result = await self.connector.resolve({"track_id": "applemusic:123", "quality": "alac-hires"})
        url = result["url"]
        first, second = await asyncio.gather(
            asyncio.to_thread(get, url, {"Range": "bytes=0-63"}),
            asyncio.to_thread(get, url, {"Range": "bytes=64-127"}),
        )
        self.assertEqual(self.session.downloads, 1)
        self.assertEqual(first[0], 206)
        self.assertEqual(first[2] + second[2], self.source.read_bytes()[:128])
        self.assertEqual(first[1]["ETag"], second[1]["ETag"])
        repeated = await self.connector.resolve({"track_id": "applemusic:123", "quality": "alac-hires"})
        self.assertEqual(repeated["sample_rate"], 96000)
        self.assertEqual(repeated["bit_depth"], 24)
        self.assertTrue(repeated["verified"])
        with self.assertRaises(HTTPError) as failed:
            await asyncio.to_thread(get, url, {"Range": "bytes=99999999-"})
        self.assertEqual(failed.exception.code, 416)

    async def test_playlist_count_is_only_known_after_all_pages(self):
        seen = []

        async def page(url):
            seen.append(url)
            if len(seen) == 1:
                return {"data": [SONG], "next": "/next-page"}
            return {"data": [SONG, SONG]}

        self.session.get_extended_api_data = page
        first = (await self.connector.playlists({"collection": "created"}))["items"][0]
        self.assertFalse(first["track_count_known"])
        await asyncio.gather(*self.connector.count_jobs.values())
        complete = (await self.connector.playlists({"collection": "created"}))["items"][0]
        self.assertTrue(complete["track_count_known"])
        self.assertEqual(complete["track_count"], 3)
        self.assertEqual(seen[-1], "/next-page")

    async def test_search_artist_portraits_share_search_and_require_exact_id(self):
        def artist(identity, path):
            return {"id": identity, "type": "artists", "attributes": {
                "name": "测试艺术家", "artwork": {"url": "https://is1-ssl.mzstatic.com/" + path + "/{w}x{h}.jpg"}}}
        data = {"results": {"songs": {"data": [SONG]}, "artists": {"data": [artist("12", "other"), artist("345", "right")]}}}
        with patch.object(self.session.api, "get_extended_api_data", return_value=data) as api:
            response = await self.connector.search({"query": "测试艺术家"})
            self.assertEqual(api.await_count, 1)
            credit = response["items"][0]["provider_data"]["artist_credits"][0]
            self.assertEqual(credit.get("image_url"), "https://is1-ssl.mzstatic.com/right/640x640.jpg")
            data["results"]["artists"]["data"].pop()
            response = await self.connector.search({"query": "测试艺术家"})
            self.assertNotIn("image_url", response["items"][0]["provider_data"]["artist_credits"][0])
        row = dict(SONG, relationships={"artists": {"data": [artist("345", "inline")]}})
        self.assertIn("/inline/", provider.track(row)["provider_data"]["artist_credits"][0]["image_url"])

    async def test_known_artist_portrait_does_not_wait_for_alias_discovery(self):
        with patch.object(self.connector, "learn_artist_aliases") as discover:
            value = await self.connector.artist_profile({"artist_id": "345", "artist_name": "测试艺术家"})
            self.assertIn("/artist/", value["image_url"])
            discover.assert_not_awaited()

    async def test_multiple_artist_ids_preserve_individual_credits(self):
        row = dict(SONG, attributes=dict(SONG["attributes"], artistName="One & Two"), relationships={
            "artists": {"data": [{"id": "12"}, {"id": "34"}]},
        })
        item = provider.track(row)
        self.assertEqual(item["artist"], "One / Two")
        self.assertEqual(item["provider_data"]["artist_credits"], [{"id": "12", "name": "One"}, {"id": "34", "name": "Two"}])
        row["relationships"]["artists"]["data"].pop()
        self.assertEqual(provider.track(row)["artist"], "One & Two")
        self.assertEqual(provider.track(row)["provider_data"]["artist_credits"], [])

    async def test_playback_ranges_do_not_download_or_stage_an_original(self):
        from types import SimpleNamespace

        model = self.source.read_bytes()
        ranges = []

        async def read(start, end):
            ranges.append((start, end))
            yield model[start:end + 1]

        async def playback(_identifier, _quality, _catalog_quality):
            return SimpleNamespace(size=len(model), read=read, source_loudness=lambda: -12.0), dict(
                quality="alac-hires", sample_rate=96000, bit_depth=24, song_id="123",
            )

        self.session.playback = playback
        result = await self.connector.resolve({"track_id": "applemusic:123", "purpose": "playback"})
        status, headers, body = await asyncio.to_thread(get, result["url"], {"Range": "bytes=500-799"})
        self.assertEqual((status, headers["Content-Range"], body),
                         (206, f"bytes 500-799/{len(model)}", model[500:800]))
        self.assertEqual(headers["X-RMusic-Integrated-Lufs"], "-12.0")
        self.assertTrue(result["loudness_header"])
        self.assertFalse(result["cache_allowed"])
        self.assertEqual(ranges, [(500, 799)])
        self.assertEqual(self.session.downloads, 0)
        self.assertFalse(self.connector.staging.exists())

    async def test_quality_and_wrapper_fail_explicitly(self):
        lossy = self.root / "lossy.m4a"
        await asyncio.to_thread(subprocess.run, [
            os.environ.get("RMUSIC_FFMPEG") or "ffmpeg", "-v", "error", "-i", str(self.source),
            "-c:a", "aac", str(lossy),
        ], check=True)
        with self.assertRaises(ValueError):
            await probe(lossy, "alac")
        self.assertTrue((await probe(lossy, "aac"))["verified"])
        with self.assertRaises(ValueError):
            await probe(self.source, "alac-lossless")
        with self.assertRaises(provider.ProviderError):
            await self.connector.resolve({"track_id": "applemusic:123", "quality": "aac"})
        with self.assertRaises(provider.ProviderError):
            await self.connector.resolve({"track_id": "applemusic:123", "quality": "alac-lossless"})
        self.assertEqual(self.session.downloads, 0)
        with self.assertRaises(provider.ProviderError):
            await self.connector.login_start({"credentials": {"address": "http://127.0.0.1:9999"}})
        self.assertTrue((await self.connector.health({}))["authenticated"])
        self.assertEqual(json.loads(self.connector.config.read_text()), {"address": "http://127.0.0.1:8080"})

    async def test_aac_fallback_uses_original_bytes_in_both_playback_modes(self):
        lossy = self.root / "lossy.m4a"
        await asyncio.to_thread(subprocess.run, [
            os.environ.get("RMUSIC_FFMPEG") or "ffmpeg", "-v", "error", "-i", str(self.source),
            "-c:a", "aac", str(lossy),
        ], check=True)
        self.session.sound = lossy

        async def options(_identifier):
            option = {"id": "aac", "format": "aac", "label": "AAC"}
            return None, [option], option

        async def playback(_identifier, _quality, _catalog_quality):
            return None, {"quality": "aac"}

        self.session.audio_options = options
        self.session.playback = playback
        original = await self.connector.resolve({"track_id":"applemusic:123", "quality":"alac-hires"})
        stream = await self.connector.resolve({"track_id":"applemusic:123", "quality":"alac", "purpose":"playback"})
        for result in (original, stream):
            self.assertEqual((result["quality"], result["format"], result["quality_label"]),
                             ("aac", "aac", "AAC · 有损回退"))
            status, _, data = await asyncio.to_thread(get, result["url"])
            self.assertEqual((status, data), (200, lossy.read_bytes()))
        self.assertEqual(self.session.downloads, 1)

    async def test_hires_priority_stages_and_reuses_a_verified_standard_original(self):
        standard = self.root / "standard.m4a"
        await asyncio.to_thread(subprocess.run, [
            os.environ.get("RMUSIC_FFMPEG") or "ffmpeg", "-v", "error", "-i", str(self.source),
            "-ar", "44100", "-c:a", "alac", str(standard),
        ], check=True)
        self.session.sound = standard

        async def options(_identifier):
            selected = {"id": "alac-lossless", "sample_rate": 44100, "bit_depth": 24}
            return None, [selected], selected

        self.session.audio_options = options
        for requested in ("alac-hires", "alac"):
            reply = await self.connector.resolve({"track_id": "applemusic:123", "quality": requested, "purpose": "original"})
            self.assertEqual(reply["quality"], "alac-lossless")
            _, _, body = await asyncio.to_thread(get, reply["url"])
            self.assertEqual(body, standard.read_bytes())
        self.assertTrue(reply["verified"])
        self.assertEqual(reply["sample_rate"], 44100)
        self.assertEqual(self.session.downloads, 1)

    async def test_temporary_wrapper_health_failure_does_not_report_logout(self):
        from gamdl.api.exceptions import GamdlApiResponseError

        async def unavailable():
            raise GamdlApiResponseError("busy", service="wrapper", status_code=503)

        self.session.authenticated = unavailable
        with self.assertRaises(GamdlApiResponseError):
            await self.connector.health({})
        self.assertIs(self.connector.session, self.session)

    async def test_disconnected_consumer_cancels_an_unshared_stage(self):
        started = asyncio.Event()
        cancelled = asyncio.Event()

        async def slow(_selected, path):
            path.write_bytes(b"temporary")
            started.set()
            try:
                await asyncio.Future()
            finally:
                cancelled.set()

        self.session.download = slow
        address = urlsplit((await self.connector.resolve({"track_id": "applemusic:123"}))["url"])
        _, writer = await asyncio.open_connection(address.hostname, address.port)
        writer.write(f"GET {address.path} HTTP/1.0\r\nHost: localhost\r\n\r\n".encode())
        await writer.drain()
        await asyncio.wait_for(started.wait(), 4)
        writer.close()
        await writer.wait_closed()
        await asyncio.wait_for(cancelled.wait(), 4)
        self.assertEqual(list(self.connector.staging.iterdir()), [])

    async def test_two_factor_can_retry_cancel_and_recovers_the_saved_binding(self):
        import httpx

        start = {"type": "apple_id", "credentials": {"address": "http://127.0.0.1:8080",
                 "username": "fixture@example.test", "password": "fixture-password"}}
        sent = []

        async def reply(address, endpoint, payload=None):
            sent.append((address, endpoint, payload))
            if payload is None:
                return httpx.Response(202, json={"kind": "two_factor", "challenge_id": "private-first"})
            if endpoint == "login":
                return httpx.Response(202, json={"kind": "two_factor", "challenge_id": "private-first"})
            if payload["code"] == "111111":
                return httpx.Response(202, json={"kind": "two_factor", "challenge_id": "private-second"})
            return httpx.Response(200, json={})

        with patch.object(provider, "wrapper_login", reply):
            challenge = await self.connector.login_start(start)
            session_id = challenge["session_id"]
            self.assertEqual(challenge["status"], "verification_required")
            self.assertNotIn("private-first", str(challenge))
            self.assertTrue((await self.connector.health({}))["login_pending"])
            self.assertEqual(await self.connector.login_start(start), challenge)
            self.assertEqual(sum(endpoint == "login" for _, endpoint, _ in sent), 1)
            retry = await self.connector.login_challenge({"session_id": session_id, "code": "111111"})
            self.assertEqual((retry["status"], retry["session_id"]), ("verification_required", session_id))
            cancel = await self.connector.login_challenge({"session_id": session_id, "code": ""})
            self.assertEqual(cancel["status"], "cancelled")
            self.assertEqual(sent[-1][2]["challenge_id"], "private-second")
            self.assertTrue((await self.connector.health({}))["authenticated"])
            challenge = await self.connector.login_start(start)
            success = await self.connector.login_challenge({"session_id": challenge["session_id"], "code": "123456"})
            self.assertEqual(success, {"status": "authenticated", "login_type": "apple_id"})
            self.assertEqual(json.loads(self.connector.config.read_text()), {"address": start["credentials"]["address"]})

    async def test_expired_challenge_does_not_accept_a_code(self):
        import httpx

        async def reply(_address, _endpoint):
            return httpx.Response(404)

        self.connector.challenge = provider.LoginChallenge("http://127.0.0.1:8080", "expired", "upstream")
        with patch.object(provider, "wrapper_login", reply):
            result = await self.connector.login_poll({"session_id": "expired"})
            self.assertEqual(result["status"], "expired")
            self.assertEqual((await self.connector.login_challenge({"session_id": "expired", "code": "123456"}))["status"], "expired")
        self.assertIsNone(self.connector.challenge)

    async def test_recommendations_load_charts_and_personal_in_parallel(self):
        fetch = self.session.get_extended_api_data
        charts = asyncio.Event()
        personal = asyncio.Event()

        async def concurrent_fetch(url):
            own, other = (charts, personal) if "/charts?" in url else (personal, charts)
            own.set()
            await asyncio.wait_for(other.wait(), 1)
            return await fetch(url)

        with patch.object(self.session, "get_extended_api_data", concurrent_fetch):
            page = await self.connector.recommendations({})
        self.assertEqual([section["id"] for section in page["sections"]], ["personal", "charts", "editorial"])

    async def test_discovery_album_artist_and_catalog_playlist(self):
        anchor = {"id": "applemusic:123", "source": "applemusic"}
        recommendation = await self.connector.recommendations({})
        self.assertEqual([section["id"] for section in recommendation["sections"]], ["personal", "charts", "editorial"])
        items = (await self.connector.playlist_tracks({"playlist_id": "pl.fixture"}))["items"]
        self.assertEqual(items[0]["id"], anchor["id"])
        album = await self.connector.related_catalog({"track": anchor, "kind": "album"})
        self.assertEqual(album["items"][0]["provider_data"]["release_id"], "234")
        artist = await self.connector.related_catalog({"track": anchor, "kind": "artist"})
        self.assertEqual(artist["collection"]["id"], "345")
        for identity in (None, "345"):
            localized = await self.connector.related_catalog({"track": anchor, "kind": "artist",
                "artist_id": identity, "artist_name": "艺人的另一种写法"})
            self.assertEqual(localized["collection"]["id"], "345")
        localized_profile = await self.connector.artist_profile({"track": anchor, "artist_name": "艺人的另一种写法"})
        self.assertEqual(localized_profile["id"], "345")
        profile = await self.connector.artist_profile({"artist_id": "345"})
        self.assertEqual(profile["description"], "简介\n第二行")
        self.assertTrue(profile["image_url"].endswith("/640x640.jpg"))
        albums = await self.connector.artist_albums({"track": anchor, "artist_id": "345"})
        self.assertEqual(albums["items"][0]["release_id"], "234")
        self.assertEqual(self.session.downloads, 0)

    async def test_playlist_append_requires_correct_owner_and_revision_and_is_idempotent(self):
        before = await self.connector.playlist_snapshot({"playlist_id": "p.123"})
        request = {"playlist_id": "p.123", "track_ids": ["applemusic:321", "applemusic:321"], "action": "add",
                   "revision": before["revision"], "account_context": self.session.context}
        for values in ({"account_context": "other"}, {"revision": "old"}, {"action": "remove"}):
            with self.assertRaises(provider.ProviderError):
                await self.connector.playlist_apply(request | values)
        self.assertEqual(self.session.appended, [])
        after = await self.connector.playlist_apply(request)
        self.assertEqual(after["track_ids"], ["applemusic:123", "applemusic:321"])
        self.assertEqual(await self.connector.playlist_apply(request), after)
        self.assertEqual(self.session.appended, ["321"])


    async def test_artist_first_page_uses_known_credit_and_popular_lookahead(self):
        anchor = provider.track(SONG)
        rows = [dict(SONG, id=str(i)) for i in range(101, 129)]
        rows[0] = dict(rows[0], relationships={})
        rows[1] = dict(rows[1], relationships={})
        paths = []

        async def fetch(url):
            paths.append(url)
            if "offset=25" in url:
                self.assertIn("include%5Bsongs%5D=artists%2Calbums", url)
                return {"data": rows[25:]}
            self.assertIn("/view/top-songs?", url)
            return {"data": rows[:25], "next": "/artist/top-songs?offset=25"}

        with patch.object(self.session.api, "get_extended_api_data", side_effect=fetch):
            listing = await self.connector.related_catalog({"track": anchor, "kind": "artist", "artist_id": "345",
                                                             "skip_profile": True, "catalog_scope": "discography"})
        self.assertEqual(len(paths), 2)
        self.assertEqual([item["id"] for item in listing["items"]], [f"applemusic:{i}" for i in range(103, 128)])
        self.assertEqual(listing["next_page"], 2)

    async def test_discography_pages_include_albums_and_credited_appearances(self):
        from urllib.parse import urlsplit
        def song(identity, person="345"):
            return dict(SONG, id=identity, relationships={
                "artists": {"data": [{"id": person, "attributes": {"name": "测试艺术家"}}]}
            })
        first = {"id": "321", "type": "albums", "attributes": {"name": "Own album", "releaseDate": "2021-01-01"}}
        second = {"id": "322", "type": "albums", "attributes": {"name": "Another album", "releaseDate": "2024-01-01"}}
        appearance = {"id": "323", "type": "albums", "attributes": {"name": "Guests", "releaseDate": "2018-01-01"}}
        requests = []
        async def payload(path):
            url = urlsplit(path)
            name = url.path
            requests.append(name)
            if name.endswith("/top-songs"):
                return {"data": [song("101"), song("102")]}
            if name.endswith("/345/albums"):
                if url.query == "offset=1":
                    return {"data": [second]}
                return {"data": [first], "next": "/v1/catalog/us/artists/345/albums?offset=1"}
            if name.endswith("/appears-on-albums"):
                return {"data": [second, appearance]}
            if name.endswith("/us/albums"):
                self.assertEqual(set(url.query.split("&")[0].removeprefix("ids=").split("%2C")), {"321", "322", "323"})
                return {"data": [
                    {**first, "relationships": {"tracks": {"data": [song("101"), song("103")]}}},
                    {**second, "relationships": {"tracks": {"data": [song("104"), song("899", person="666")]}}},
                    {**appearance, "relationships": {"tracks": {"data": [], "next": "/v1/catalog/us/albums/323/tracks?offset=2"}}},
                ]}
            if name.endswith("/323/tracks"):
                self.assertEqual(url.query, "offset=2")
                return {"data": [song("105"), song("900", person="666")]}
            raise AssertionError(path)
        api = self.session.api
        with patch.object(provider, "PAGE_SIZE", 2), patch.object(api, "get_extended_api_data", side_effect=payload):
            albums = await self.connector.discography_page(api, "345", "albums", 1, False)
            last = await self.connector.discography_page(api, "345", "albums", 2, False)
            self.assertEqual([x["release_id"] for x in albums["items"] + last["items"]], ["321", "322", "323"])
            self.assertEqual(albums["next_page"], 2)
            self.assertEqual(last["total"], 3)
            pages = [await self.connector.discography_page(api, "345", "songs", n, False) for n in range(1, 4)]
            self.assertEqual([x["id"] for page in pages for x in page["items"]], [f"applemusic:{n}" for n in range(101, 106)])
            self.assertEqual([page["next_page"] for page in pages], [2, 3, None])
            self.assertEqual(pages[-1]["total"], 5)
            before = len(requests)
            self.assertEqual(await self.connector.discography_page(api, "345", "songs", 2, False) | {"total": None}, pages[1])
            self.assertEqual(len(requests), before)
            for sort, album_ids, song_ids in [
                ("release_new", ["322", "321", "323"], [104, 101, 103, 105]),
                ("release_old", ["323", "321", "322"], [105, 101, 103, 104]),
            ]:
                sorted_albums = [await self.connector.discography_page(api, "345", "albums", n, False, sort) for n in (1, 2)]
                sorted_songs = [await self.connector.discography_page(api, "345", "songs", n, False, sort) for n in (1, 2)]
                self.assertEqual([item["release_id"] for page in sorted_albums for item in page["items"]], album_ids)
                self.assertEqual([item["id"] for page in sorted_songs for item in page["items"]], [f"applemusic:{n}" for n in song_ids])
            hot = await self.connector.discography_page(api, "345", "songs", 1, False, "hot")
            self.assertEqual([item["id"] for item in hot["items"]], ["applemusic:101", "applemusic:102"])

    async def test_artist_aliases_require_two_credited_recordings_and_share_the_catalogue(self):
        def artist(identity):
            return {"id": identity, "type": "artists", "attributes": {"name": "测试艺术家"}}

        def recording(identity, person, number):
            return {**SONG, "id": identity,
                    "attributes": {**SONG["attributes"], "name": f"作品 {number}", "isrc": f"USQA126{number:05}"},
                    "relationships": {**SONG["relationships"], "artists": {"data": [artist(person)]}}}

        first = [recording("101", "345", 1), recording("102", "345", 2)]
        duplicate = [recording("201", "456", 1), recording("202", "456", 2), recording("203", "456", 3)]
        unrelated = [recording("301", "789", 1), recording("302", "789", 4)]
        first_album = {"id": "1000", "type": "albums", "attributes": {"name": "旧资料专辑"}}
        other_album = {"id": "2000", "type": "albums", "attributes": {"name": "较全的专辑"}}

        async def payload(url):
            path = urlsplit(url).path
            if path.endswith("/search"):
                if "types=artists" in url:
                    return {"results": {"artists": {"data": [artist(key) for key in ("345", "456", "789")]}}}
                return {"results": {"songs": {"data": first + duplicate + unrelated}}}
            if path.endswith("/top-songs"):
                return {"data": {"345": first, "456": duplicate, "789": unrelated}[path.split("/")[-3]]}
            if path.endswith("/appears-on-albums"):
                return {"data": []}
            if path.endswith("/artists/345/albums"):
                return {"data": [first_album]}
            if path.endswith("/artists/456/albums"):
                return {"data": [other_album, first_album]}
            if path.endswith("/us/albums"):
                return {"data": [{**album, "relationships": {"tracks": {"data": rows}}}
                                 for album, rows in ((first_album, first), (other_album, duplicate))]}
            if path.endswith("/artists/456"):
                return {"data": [{**artist("456"), "attributes": {"editorialNotes": {"standard": "同一份艺人简介"}}}]}
            raise AssertionError(url)

        api = self.session.api
        with patch.object(api, "get_extended_api_data", side_effect=payload):
            await self.connector.artist_aliases.discover(api, "345", "测试艺术家")
            self.assertEqual(self.connector.artist_aliases.group("us", "456"), ("345", ["456", "345"]))
            self.assertEqual(self.connector.artist_aliases.group("us", "789"), ("789", ["789"]))
            self.assertEqual(provider.ArtistAliases(self.connector.artist_aliases.path).group("us", "456")[0], "345")
            page = await self.connector.search({"query": "测试艺术家"})
            self.assertEqual([item["provider_data"]["artist_ids"] for item in page["items"]],
                             [["345"]] * 5 + [["789"]] * 2)
            for identity in ("345", "456"):
                request = {"track": {"id": "applemusic:123", "source": "applemusic"}, "artist_id": identity}
                artists = await self.connector.related_catalog(request | {"kind": "artist", "catalog_scope": "discography"})
                self.assertEqual(artists["collection"]["id"], identity)
                self.assertEqual(artists["total"], 5)
                for item in artists["items"]:
                    self.assertIn(identity, item["provider_data"]["artist_ids"])
                    self.assertEqual([person["id"] for person in item["provider_data"]["artist_credits"]], ["345"])
                releases = await self.connector.artist_albums(request | {"catalog_scope": "discography"})
                self.assertEqual([item["release_id"] for item in releases["items"]], ["2000", "1000"])
                profile = await self.connector.artist_profile({"artist_id": identity})
                self.assertEqual(profile["id"], identity)
                self.assertEqual(profile["description"], "同一份艺人简介")
            self.assertEqual(self.session.downloads, 0)


class MediaStageTests(unittest.IsolatedAsyncioTestCase):
    async def test_simultaneous_downloads_open_both_files_when_the_idle_cache_can_hold_one(self):
        import assets
        from unittest.mock import AsyncMock

        started = asyncio.Queue()
        finish = asyncio.Event()

        async def download(data, output):
            started.put_nowait(data)
            await finish.wait()
            output.write_bytes(data)

        with tempfile.TemporaryDirectory() as root, patch.object(assets, "MAX_FILE", 10), patch.object(assets, "probe", AsyncMock(return_value={})):
            slots = assets.DownloadSlots()
            slots.configure(3)
            stage = assets.MediaStage(Path(root), download, slots)
            tracks = [b"first!", b"second"]
            urls = [stage.issue((str(i), "alac-hires"), original=data)[0] for i, data in enumerate(tracks)]
            readers = [asyncio.create_task(stage.open(urlsplit(url).path)) for url in urls]
            try:
                for _ in tracks:
                    await asyncio.wait_for(started.get(), 2)
                finish.set()
                results = await asyncio.gather(*readers, return_exceptions=True)
                for expected, result in zip(tracks, results):
                    if isinstance(result, BaseException):
                        raise result
                    stream, _ = result
                    with stream:
                        self.assertEqual(stream.read(), expected)
                self.assertEqual(sum(asset.size for _, asset in stage.assets.values()), 6)
            finally:
                await stage.close()

    async def test_original_staging_evicts_over_budget_and_rejects_oversized_files(self):
        import assets
        from unittest.mock import AsyncMock

        async def download(size, path):
            path.write_bytes(b"x" * size)

        def fetch(url):
            try:
                with urlopen(url) as response:
                    return response.status, response.read()
            except HTTPError as error:
                with error:
                    return error.code, b""

        with tempfile.TemporaryDirectory() as root, patch.object(assets, "MAX_FILE", 10), patch.object(assets, "probe", AsyncMock(return_value={})):
            stage = assets.MediaStage(Path(root), download, assets.DownloadSlots())
            first = ("first", "alac-hires")
            second = ("second", "alac-hires")
            try:
                for key, size in ((first, 5), (second, 6)):
                    url, _ = stage.issue(key, original=size)
                    self.assertEqual(await asyncio.to_thread(fetch, url), (200, b"x" * size))
                self.assertEqual(list(stage.assets), [second])
                oversized, _ = stage.issue(("large", "alac-hires"), original=11)
                self.assertEqual((await asyncio.to_thread(fetch, oversized))[0], 413)
                self.assertEqual(list(stage.assets), [second])
                self.assertEqual(len(list(Path(root).iterdir())), 1)
            finally:
                await stage.close()

    async def test_original_staging_uses_memory_and_spills_only_on_capacity(self):
        import assets
        import errno
        from unittest.mock import AsyncMock
        from urllib.request import Request

        with tempfile.TemporaryDirectory() as root, patch.object(assets, "probe", AsyncMock(return_value={})):
            memory = Path(root) / "memory"
            disk = Path(root) / "ssd"
            paths = []

            async def download(track, output, reserved=0):
                paths.append((track, output.parent.parent))
                output.write_bytes(b"fixture audio")
                if track == "over" and reserved:
                    raise OSError(errno.ENOSPC, "tmpfs budget")

            def fetch(url, reserve):
                with urlopen(Request(url, headers={"X-RMusic-Memory-Stage": str(reserve)})) as response:
                    return response.headers.get("X-RMusic-Staged-Tier"), response.read()

            stage = assets.MediaStage(disk, download, assets.DownloadSlots())
            try:
                reserve = assets.staging_size(1024)
                for key, allowance, tier in (("fits", reserve, "memory"), ("over", reserve, None), ("no-room", 0, None)):
                    url, _ = stage.issue((key, "alac"), original=key, memory=memory)
                    self.assertEqual(await asyncio.to_thread(fetch, url, allowance), (tier, b"fixture audio"))
                self.assertEqual(paths, [("fits", memory), ("over", memory), ("over", disk), ("no-room", disk)])
                self.assertEqual(len(list(memory.iterdir())), 1)
            finally:
                await stage.close()

    async def test_prefetch_reserves_playback_capacity_and_busy_serializes_new_downloads(self):
        slots = provider.DownloadSlots()
        slots.configure(3)
        started = asyncio.Queue()

        async def run(name, priority, finish):
            async with slots.slot(priority):
                started.put_nowait(name)
                await finish.wait()

        async def next_started():
            return await asyncio.wait_for(started.get(), 2)

        finish_current = asyncio.Event()
        finish_background = asyncio.Event()
        finish_waiting = asyncio.Event()
        tasks = []

        def launch(name, priority, finish):
            task = asyncio.create_task(run(name, priority, finish))
            tasks.append(task)
            return task

        try:
            prefetch = launch("next", "next", asyncio.Event())
            self.assertEqual(await next_started(), "next")
            launch("background", "background", finish_background)
            self.assertEqual(await next_started(), "background")
            launch("waiting-background", "background", finish_waiting)
            launch("current", "playback", finish_current)
            self.assertEqual(await next_started(), "current")
            self.assertEqual(slots.active, 3)
            slots.busy()
            with self.assertRaises(asyncio.CancelledError):
                await prefetch
            launch("new-current", "playback", finish_waiting)
            finish_background.set()
            await asyncio.sleep(0)
            self.assertTrue(started.empty())
            finish_current.set()
            self.assertEqual(await next_started(), "new-current")
            self.assertEqual(slots.active, 1)
            with self.assertRaises(PrefetchDeferred):
                async with slots.slot("next"):
                    self.fail("busy Wrapper should defer prefetch")
            finish_waiting.set()
            self.assertEqual(await next_started(), "waiting-background")
            await asyncio.gather(*tasks, return_exceptions=True)
        finally:
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)

    async def test_whole_download_survives_a_brief_reader_reconnect(self):
        import time
        from assets import Asset, MediaStage

        with tempfile.TemporaryDirectory() as root:
            file = Path(root) / "track.m4a"
            file.write_bytes(b"complete audio")
            stage = MediaStage(Path(root), None, provider.DownloadSlots())
            key = ("123", "alac")
            started = asyncio.Event()
            release = asyncio.Event()
            count = 0

            async def prepare(requested, _original, _priority, _memory, _reserved):
                nonlocal count
                count += 1
                started.set()
                await release.wait()
                asset = Asset(file, file.stat().st_size, '"fixture"', {})
                stage.assets[requested] = (time.monotonic() + 30, asset)
                return asset

            stage.prepare = prepare
            try:
                url, _ = stage.issue(key)
                first = asyncio.create_task(stage.open(urlsplit(url).path))
                await started.wait()
                first.cancel()
                with self.assertRaises(asyncio.CancelledError):
                    await first
                self.assertFalse(stage.jobs[key].task.cancelled())
                replacement, _ = stage.issue(key)
                release.set()
                stream, _ = await stage.open(urlsplit(replacement).path)
                with stream:
                    self.assertEqual(stream.read(), b"complete audio")
                self.assertEqual(count, 1)
            finally:
                await stage.close()


class GamdlContractTests(unittest.IsolatedAsyncioTestCase):
    async def test_equivalent_catalog_metadata_supplies_artwork_under_original_id(self):
        from types import SimpleNamespace
        from unittest.mock import AsyncMock
        from gamdl.api.exceptions import GamdlApiResponseError

        missing = GamdlApiResponseError("missing", service="apple_music", status_code=404)
        artwork = "https://is1-ssl.mzstatic.com/image/{w}x{h}bb.jpg"
        row = dict(SONG, id="456", attributes=dict(SONG["attributes"], artwork={"url": artwork}))
        lookup = AsyncMock(return_value={"data": [row]})
        api = SimpleNamespace(storefront="cn", get_song=AsyncMock(side_effect=missing), get_extended_api_data=lookup)
        with tempfile.TemporaryDirectory() as root:
            connector = provider.Connector(Path(root))
            connector.session = provider.GamdlSession(None, None, api, "test")
            metadata = await connector.metadata({"track": {"id": "applemusic:123", "source": "applemusic"}})
        self.assertEqual(metadata["track"]["id"], "applemusic:123")
        self.assertEqual(metadata["track"]["recording_id"], "applemusic:123")
        self.assertEqual(metadata["track"]["cover_url"], "https://is1-ssl.mzstatic.com/image/640x640bb.jpg")
        lookup.assert_awaited_once_with("/v1/catalog/cn/songs?filter%5Bequivalents%5D=123&include=artists%2Calbums")

    async def test_missing_catalog_id_uses_current_storefront_equivalent(self):
        from types import SimpleNamespace
        from unittest.mock import AsyncMock, call
        from gamdl.api.exceptions import GamdlApiResponseError

        missing = GamdlApiResponseError("missing", service="apple_music", status_code=404)
        lookup = AsyncMock(return_value={"data": [{"id": "456"}]})
        session = provider.GamdlSession(None, None, SimpleNamespace(storefront="cn", get_extended_api_data=lookup), "test")
        available = provider.SelectedRendition(float("inf"), SimpleNamespace(id="456"), None, {"quality": "alac-lossless"})
        with patch.object(session, "select_rendition", new_callable=AsyncMock,
                          side_effect=[missing, available]) as select:
            self.assertIs(await session.rendition("123", "alac-hires", "Lossless"), available)
            self.assertIs(await session.rendition("123", "alac-hires"), available)
        self.assertEqual(select.await_args_list, [call("123", "alac-hires", "Lossless"), call("456", "alac-hires", None)])
        lookup.assert_awaited_once_with("/v1/catalog/cn/songs?filter%5Bequivalents%5D=123")

    async def test_catalog_miss_without_equivalent_is_distinct_from_rate_limit(self):
        from types import SimpleNamespace
        from unittest.mock import AsyncMock
        from gamdl.api.exceptions import GamdlApiResponseError, GamdlRateLimitError

        lookup = AsyncMock(return_value={"data": []})
        session = provider.GamdlSession(None, None, SimpleNamespace(storefront="cn", get_extended_api_data=lookup), "test")
        missing = GamdlApiResponseError("missing", service="apple_music", status_code=404)
        with patch.object(session, "select_rendition", new_callable=AsyncMock, side_effect=missing):
            with self.assertRaises(provider.ProviderError) as unavailable:
                await session.rendition("123", "alac-hires")
        self.assertEqual(unavailable.exception.code, "not_found")
        lookup.assert_awaited_once()
        lookup.reset_mock()
        limited = GamdlRateLimitError(service="apple_music")
        with patch.object(session, "select_rendition", new_callable=AsyncMock, side_effect=limited):
            with self.assertRaises(GamdlRateLimitError):
                await session.rendition("123", "alac-hires")
        lookup.assert_not_awaited()

    async def test_original_stall_retries_and_advancing_bytes_extend_the_deadline(self):
        from types import SimpleNamespace

        attempts = 0
        song = SimpleNamespace(id="123")
        selected = SimpleNamespace(song=song, stream=SimpleNamespace(codec="alac"))
        session = provider.GamdlSession(None, None, object(), "test")

        def progress(emitted):
            return SimpleNamespace(stream=SimpleNamespace(total_bytes=5, emitted_bytes=emitted))

        async def download(_song, output, *, progress_callback, **_settings):
            nonlocal attempts
            attempts += 1
            self.assertFalse(output.exists())
            if attempts == 1:
                output.write_bytes(b"partial")
                for _ in range(20):
                    progress_callback(progress(1))
                    await asyncio.sleep(0.01)
            else:
                for count in range(1, 6):
                    await asyncio.sleep(0.03)
                    progress_callback(progress(count))
                output.write_bytes(b"audio")

        with tempfile.TemporaryDirectory() as root, \
             patch("gamdl.download.Downloader", return_value=SimpleNamespace(download=download)), \
             patch.object(provider, "DOWNLOAD_STALL_SECONDS", 0.1):
            output = Path(root) / "track.m4a"
            await session.download(selected, output)
            self.assertEqual(attempts, 2)
            self.assertEqual(output.read_bytes(), b"audio")

    async def test_real_gamdl_parses_one_master_for_both_lossless_tiers(self):
        from types import SimpleNamespace

        import m3u8
        from gamdl.media.stream import StreamTransport

        master_url = "https://fixture.invalid/master.m3u8"
        master = m3u8.loads(
            "#EXTM3U\n"
            '#EXT-X-STREAM-INF:BANDWIDTH=1200000,AUDIO="audio-alac-stereo-44-16"\n'
            "standard.m3u8\n"
            '#EXT-X-STREAM-INF:BANDWIDTH=3600000,AUDIO="audio-alac-stereo-96-24"\n'
            "hires.m3u8\n", uri=master_url,
        )
        requests = []

        async def get_song(identifier, **_kwargs):
            return {"data": [{"type": "songs", "id": identifier, "attributes": {"playParams": {"id": identifier}}}]}

        async def get_playback(identifier):
            self.assertEqual(identifier, "123")
            return {"songList": [{"hls-playlist-url": master_url}]}

        async def get_manifest(_transport, url):
            requests.append(url)
            return master

        session = provider.GamdlSession(None, SimpleNamespace(get_playback=get_playback),
                                        SimpleNamespace(get_song=get_song), "test")
        with patch.object(StreamTransport, "get_manifest", get_manifest):
            _, options, default = await session.audio_options("123")
        self.assertEqual(requests, [master_url])
        self.assertEqual([(item["id"], item["sample_rate"], item["bit_depth"]) for item in options],
                         [("alac-lossless", 44100, 16), ("alac-hires", 96000, 24)])
        self.assertEqual(default, {"id": "alac-hires", "sample_rate": 96000, "bit_depth": 24})

    async def test_seek_only_fetches_initialization_and_intersecting_fragments(self):
        from types import SimpleNamespace

        import m3u8
        from gamdl.api.exceptions import GamdlApiResponseError
        from progressive import Playback

        manifest = m3u8.loads(
            '#EXTM3U\n#EXT-X-MAP:URI="track.mp4",BYTERANGE="8@0"\n'
            '#EXTINF:15,\n#EXT-X-BYTERANGE:3@8\ntrack.mp4\n'
            '#EXTINF:15,\n#EXT-X-BYTERANGE:4\ntrack.mp4\n'
            '#EXTINF:15,\n#EXT-X-BYTERANGE:3\ntrack.mp4\n#EXT-X-ENDLIST\n',
            uri="https://fixture.invalid/track.m3u8",
        )

        async def get_manifest():
            return manifest

        attempts = []

        class Streamer:
            decryption_method = "none"

            def __init__(self, source, *, wrapper_api, concurrency):
                self.source = source
                self.parts = iter((b"\0\0\0\x08ftyp", b"bc", b"de", b"fgh"))

            async def __aenter__(self):
                selected = (await self.source.get_manifest()).segments
                attempts.append([seg.byterange for seg in selected])
                if len(attempts) == 1:
                    raise GamdlApiResponseError("Wrapper busy", service="wrapper", status_code=503)
                return self

            async def __aexit__(self, *_args):
                pass

            async def __anext__(self):
                try:
                    return next(self.parts)
                except StopIteration:
                    raise StopAsyncIteration from None

        playback = await Playback.prepare(SimpleNamespace(get_manifest=get_manifest, drm_free=True), None, 1024)
        self.assertEqual((playback.media_size, playback.offsets), (18, (8, 11, 15)))
        with patch("gamdl.stream.Streamer", Streamer):
            shift = playback.index_size
            self.assertEqual(b"".join([chunk async for chunk in playback.read(12 + shift, 16 + shift)]), b"cdefg")
            self.assertEqual(b"".join([chunk async for chunk in playback.read(13 + shift, 16 + shift)]), b"defg")
            refreshed = await Playback.prepare(playback.source, None, 1024, playback.buffer)
            self.assertEqual(b"".join([chunk async for chunk in refreshed.read(12 + shift, 16 + shift)]), b"cdefg")
        self.assertEqual(attempts, [["4@11", "3"], ["4@11", "3"]])

    async def test_interrupted_fragment_retries_without_replaying_completed_audio(self):
        from types import SimpleNamespace

        import m3u8
        from progressive import Playback

        manifest = m3u8.loads(
            '#EXTM3U\n#EXT-X-MAP:URI="track.mp4",BYTERANGE="8@0"\n'
            '#EXTINF:14.9333,\n#EXT-X-BYTERANGE:3@8\ntrack.mp4\n'
            + '#EXTINF:14.9333,\n#EXT-X-BYTERANGE:3\ntrack.mp4\n' * 3
            + '#EXT-X-ENDLIST\n',
            uri="https://fixture.invalid/track.m3u8",
        )

        async def get_manifest():
            return manifest

        fragments = [b"abc", b"def", b"ghi", b"jkl"]
        for interrupted, partial, failure in product(
            range(len(fragments)), range(3), (OSError("connection interrupted"), StopAsyncIteration()),
        ):
            with self.subTest(interrupted=interrupted, partial=partial, failure=type(failure).__name__):
                attempts = []

                class Streamer:
                    decryption_method = "none"

                    def __init__(self, source, *, wrapper_api, concurrency):
                        self.source = source

                    async def __aenter__(self):
                        segments = (await self.source.get_manifest()).segments
                        attempts.append([item.byterange for item in segments])
                        init = b"\0\0\0\x08ftyp"
                        if len(attempts) == 1:
                            prefix = [b"x" * partial] if partial else []
                            self.parts = iter([init, *fragments[:interrupted], *prefix, failure])
                        else:
                            self.parts = iter([init, *fragments[interrupted:]])
                        return self

                    async def __aexit__(self, *_args):
                        pass

                    async def __anext__(self):
                        part = next(self.parts, StopAsyncIteration())
                        if isinstance(part, Exception):
                            raise part
                        return part

                playback = await Playback.prepare(
                    SimpleNamespace(get_manifest=get_manifest, drm_free=True), None, 1024,
                )
                with patch("gamdl.stream.Streamer", Streamer):
                    parts = [chunk async for chunk in playback.read(8 + playback.index_size, playback.size - 1)]
                    self.assertEqual(parts, fragments)
                    cached = [chunk async for chunk in playback.read(8 + playback.index_size, playback.size - 1)]
                    self.assertEqual(cached, parts)
                self.assertEqual(attempts, [["3@8", "3", "3", "3"],
                    [f"3@{8 + interrupted * 3}", *["3"] * (len(fragments) - interrupted - 1)]])

    async def test_playback_ranges_share_only_the_same_unexpired_wrapper_context(self):
        import asyncio
        from types import SimpleNamespace
        from unittest.mock import AsyncMock
        from progressive import playback_wrapper

        get_context = AsyncMock(side_effect=[{"value": i} for i in range(5)])
        wrapper = SimpleNamespace(get_context=get_context)
        playback = playback_wrapper(wrapper)
        now = 200
        with patch("progressive.monotonic", side_effect=lambda: now):
            results = await asyncio.gather(*[playback.get_context("song", "key") for _ in range(3)])
            self.assertEqual(results, [{"value": 0}] * 3)
            get_context.assert_awaited_once_with("song", "key")
            self.assertEqual(await playback.get_context("song", "another-key"), {"value": 1})
            self.assertEqual(await playback.get_context("another-song", "another-key"), {"value": 2})
            self.assertEqual(await playback_wrapper(wrapper).get_context("another-song", "another-key"), {"value": 3})
            now += 91
            self.assertEqual(await playback.get_context("another-song", "another-key"), {"value": 4})

    def test_recent_fragments_share_a_bounded_ram_budget(self):
        from progressive import FragmentBuffer

        buffer = FragmentBuffer(limit=6)
        buffer.put(("first", 0, 3), b"abc")
        buffer.put(("second", 0, 3), b"def")
        self.assertEqual(buffer.get(("first", 0, 3)), b"abc")
        buffer.put(("first", 3, 6), b"123")
        self.assertIsNone(buffer.get(("second", 0, 3)))
        buffer.put(("oversize", 0, 7), b"1234567")
        self.assertEqual(buffer.size, 6)

    async def test_syllable_lyrics_keep_verified_durations_and_fall_back_to_lines(self):
        from gamdl.media import Song
        from gamdl.media.song.lyrics import Lyrics

        xml = '<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s" end="2s"><span begin="1s" end="1.4s">Test</span></p></div></body></tt>'
        lyrics = Lyrics.from_ttml(xml, syllable=True)
        session = provider.GamdlSession(None, None, object(), "test")
        with patch.object(Song, "get_lyrics", return_value=lyrics):
            document = await session.lyrics("123")
        self.assertEqual(document["format"], "enhanced_lrc")
        self.assertEqual(document["word_timing"][0]["words"], [{"time": 1, "duration": 0.4, "text": "Test"}])
        line_only = xml.replace('<span begin="1s" end="1.4s">Test</span>', "Test")
        with patch.object(Song, "get_lyrics", side_effect=[None, Lyrics.from_ttml(line_only)]):
            fallback = await session.lyrics("123")
        self.assertEqual(fallback["format"], "lrc")
        self.assertNotIn("word_timing", fallback)

    async def test_track_quality_changes_with_the_variants_without_reading_media(self):
        from types import SimpleNamespace

        from gamdl.media import Song, SongCodec
        from gamdl.media.exceptions import StreamNotAvailableError

        observed = []

        async def get_stream(song, *, codec=None, codec_priority=None, wrapper_api):
            observed.append((song.id, codec or codec_priority))
            if song.id == "125" or (song.id == "124" and codec == SongCodec.ALAC_HIRES):
                raise StreamNotAvailableError("unavailable")
            if codec == SongCodec.ALAC:
                codec = SongCodec.ALAC_HIRES if song.id == "123" else SongCodec.ALAC_LOSSLESS
            group = "audio-alac-stereo-96-24" if codec == SongCodec.ALAC_HIRES else "audio-alac-stereo-44-16"
            return SimpleNamespace(codec=codec, audio_group=group)

        with patch.object(Song, "get_stream", get_stream):
            session = provider.GamdlSession(None, object(), object(), "test")
            _, both, best = await session.audio_options("123")
            _, standard, baseline = await session.audio_options("124")
            _, empty, missing = await session.audio_options("125")
            self.assertEqual(len(observed), 9)
            self.assertEqual((await session.audio_options("123"))[1], both)
            self.assertEqual(len(observed), 9)
        self.assertEqual([(row["sample_rate"], row["bit_depth"]) for row in both], [(44100, 16), (96000, 24)])
        self.assertEqual([row["id"] for row in standard], ["alac-lossless"])
        self.assertEqual(best["sample_rate"], 96000)
        self.assertEqual(baseline["sample_rate"], 44100)
        self.assertEqual(empty, [])
        self.assertIsNone(missing)

    async def test_playback_uses_exact_wrapper_specs_and_reuses_selected_manifest(self):
        from types import SimpleNamespace
        from unittest.mock import AsyncMock
        from gamdl.media import SongCodec
        from gamdl.media.song.stream import SongStreamResolver

        standard = SimpleNamespace(codec=SongCodec.ALAC_LOSSLESS, audio_group="audio-alac-stereo-44-16", bitrate=900000)
        hires = SimpleNamespace(codec=SongCodec.ALAC_HIRES, audio_group="audio-alac-stereo-96-24", bitrate=2300000)
        session = provider.GamdlSession(None, object(), object(), "test")
        manifest = object()
        with (patch.object(SongStreamResolver, "get_hls_streams", new_callable=AsyncMock, return_value=(standard, hires)) as master,
              patch.object(SongStreamResolver, "get_stream", new_callable=AsyncMock) as fallback,
              patch.object(provider.Playback, "prepare", new_callable=AsyncMock, return_value=manifest) as prepare):
            for _ in range(2):
                prepared, attrs = await session.playback("123", "alac-lossless", "Lossless")
                self.assertIs(prepared, manifest)
            self.assertEqual(attrs, {"quality": "alac-lossless", "sample_rate": 44100, "bit_depth": 16, "song_id": "123"})
            master.assert_awaited_once()
            prepare.assert_awaited_once()
            self.assertIs((await session.rendition("123", "alac", "Lossless")).stream, hires)
            master.return_value = (standard,)
            self.assertIs((await session.rendition("124", "alac", "Lossless")).stream, standard)
            fallback.assert_not_awaited()
            fallback.return_value = hires
            self.assertIs((await session.rendition("125", "alac", "Hi-Res Lossless")).stream, hires)
            fallback.assert_awaited_once_with(codec=SongCodec.ALAC)
            fallback.reset_mock()
            fallback.return_value = standard
            self.assertIs((await session.rendition("126", "alac-hires", "Hi-Res Lossless")).stream, standard)
            fallback.assert_awaited_once_with(codec=SongCodec.ALAC)

    async def test_lossy_only_release_falls_back_automatically_and_respects_strict_lossless(self):
        from types import SimpleNamespace
        from unittest.mock import AsyncMock
        from gamdl.media import Song, SongCodec
        from gamdl.media.song.stream import SongStreamResolver

        session = provider.GamdlSession(None, object(), object(), "test")
        with (patch.object(SongStreamResolver, "get_hls_streams", new_callable=AsyncMock) as probe,
              patch.object(SongStreamResolver, "get_stream", new_callable=AsyncMock,
                           return_value=SimpleNamespace(codec=SongCodec.AAC)) as fallback,
              patch.object(Song, "get_metadata", new_callable=AsyncMock,
                           return_value={"attributes": {"audioTraits": ["lossy-stereo"]}})):
            first = await session.rendition("123", "alac")
            self.assertEqual(first.audio, {"quality": "aac"})
            self.assertIs(first, await session.rendition("123", "alac-hires"))
            with self.assertRaises(provider.ProviderError) as rejected:
                await session.rendition("123", "alac-lossless")
        fallback.assert_awaited_once()
        self.assertEqual(fallback.call_args.kwargs["codec_priority"][0], SongCodec.AAC)
        self.assertEqual(rejected.exception.code, "quality_unavailable")
        self.assertIn("仅提供有损音源", str(rejected.exception))
        probe.assert_not_awaited()

    async def test_actual_gamdl_connects_through_wrapper_v2_contract(self):
        import httpx
        routes = []

        def transport(request):
            routes.append(request.url.path)
            data = {
                "/info": {"version": "1.0.1", "protocol_version": 1, "architecture": "x86_64",
                          "profile": "apple-music-1109-x86_64", "context_supported": True,
                          "context_format": "temari", "decryption": "client_side"},
                "/session": {"state": "authenticated"},
                "/session/credentials": {"dev_token": "sample-only", "music_user_token": "sample-session"},
                "/v1/me/account": {"meta": {"subscription": {"active": True, "storefront": "jp"}}},
            }
            return httpx.Response(200, json=data[request.url.path])

        client = httpx.AsyncClient(transport=httpx.MockTransport(transport))
        with patch.object(httpx, "AsyncClient", return_value=client):
            session = await provider.GamdlSession.connect("http://127.0.0.1:8080")
            self.addAsyncCleanup(session.close)
            self.assertEqual(session.api.storefront, "jp")
            self.assertNotIn("sample-session", session.context)
            self.assertEqual(routes, ["/info", "/info", "/session", "/session/credentials", "/v1/me/account"])

    async def test_managed_recovery_keeps_account_when_apple_renews_tokens(self):
        import httpx

        generation = "1"
        native_calls = []
        tokens = []

        def transport(request):
            path = request.url.path
            if request.url.host == "127.0.0.1":
                native_calls.append((request.method, path))
            status = {"state": "authenticated", "account_id": "a" * 32, "session_generation": generation}
            if path == "/v1/me/account":
                tokens.append(request.headers["cookie"].removeprefix("media-user-token="))
            data = {
                "/info": {"version": "1.0.1", "protocol_version": 1, "architecture": "x86_64",
                          "profile": "apple-music-1109-x86_64", "context_supported": True,
                          "context_format": "temari", "decryption": "client_side",
                          "features": ["managed_recovery_v1"]},
                "/session": status,
                "/session/credentials": dict(status, dev_token="sample-only", music_user_token=f"token-{generation}"),
                "/v1/me/account": {"meta": {"subscription": {"active": True, "storefront": "jp"}}},
                "/playback": {"songList": []},
            }
            return httpx.Response(200, json=data[path])

        factory = httpx.AsyncClient
        with patch.object(httpx, "AsyncClient", side_effect=lambda **kwargs: factory(
            transport=httpx.MockTransport(transport), **kwargs,
        )):
            session = await provider.GamdlSession.connect("http://127.0.0.1:8080")
        self.addAsyncCleanup(session.close)
        context = session.context
        generation = "2"
        self.assertEqual(await session.wrapper.get_playback("123"), {"songList": []})
        self.assertTrue(await session.authenticated())
        self.assertEqual(session.context, context)
        self.assertEqual(tokens, ["token-1", "token-2"])
        self.assertEqual(native_calls, [("GET", path) for path in (
            "/info", "/session/credentials", "/playback", "/session", "/session/credentials",
        )])

    async def test_wrapper_busy_recovers_within_one_session_and_playback_request(self):
        from collections import Counter
        from unittest.mock import AsyncMock

        import httpx
        from httpx_retries import Retry

        routes = Counter()
        data = {
            "/info": {"version": "1.0.1", "protocol_version": 1, "architecture": "x86_64",
                      "profile": "apple-music-1109-x86_64", "context_supported": True,
                      "context_format": "temari", "decryption": "client_side"},
            "/session": {"state": "authenticated"},
            "/session/credentials": {"dev_token": "sample-only", "music_user_token": "sample-session"},
            "/v1/me/account": {"meta": {"subscription": {"active": True, "storefront": "jp"}}},
            "/playback": {"songList": []},
        }

        def transport(request):
            path = request.url.path
            routes[path] += 1
            if path in ("/session", "/playback") and routes[path] <= 3:
                return httpx.Response(503, json={"code": "worker_busy"})
            return httpx.Response(200, json=data[path])

        client = httpx.AsyncClient(transport=httpx.MockTransport(transport))
        with (patch.object(httpx, "AsyncClient", return_value=client),
              patch.object(Retry, "asleep", new_callable=AsyncMock)):
            session = await provider.GamdlSession.connect("http://127.0.0.1:8080")
            self.addAsyncCleanup(session.close)
            self.assertEqual(await session.wrapper.get_playback("123"), data["/playback"])
            session.download_slots.configure(3)
            with self.assertRaises(PrefetchDeferred):
                async with session.download_slots.slot("next"):
                    self.fail("Wrapper 503 must suspend speculative downloads")
        self.assertEqual(routes["/session"], 4)
        self.assertEqual(routes["/playback"], 4)
        self.assertEqual(routes["/session/credentials"], 1)

    async def test_expired_wrapper_restores_once_and_retries_playback(self):
        import httpx

        state = "authenticated"
        restored = 0
        restore_available = True
        data = {
            "/info": {"version": "1.0.1", "protocol_version": 1, "architecture": "x86_64",
                      "profile": "apple-music-1109-x86_64", "context_supported": True,
                      "context_format": "temari", "decryption": "client_side"},
            "/session/credentials": {"dev_token": "sample-only", "music_user_token": "sample-session"},
            "/v1/me/account": {"meta": {"subscription": {"active": True, "storefront": "jp"}}},
        }

        def transport(request):
            nonlocal state, restored
            path = request.url.path
            if path == "/session":
                return httpx.Response(200, json={"state": state})
            if path == "/session/restore":
                restored += 1
                self.assertEqual(request.method, "POST")
                if not restore_available:
                    return httpx.Response(403, json={"code": "session_expired"})
                state = "authenticated"
                return httpx.Response(200, json={"state": state})
            if path == "/playback":
                if state != "authenticated":
                    return httpx.Response(403, json={"code": "session_expired"})
                return httpx.Response(200, json={"songList": []})
            return httpx.Response(200, json=data[path])

        client = httpx.AsyncClient(transport=httpx.MockTransport(transport))
        with patch.object(httpx, "AsyncClient", return_value=client):
            session = await provider.GamdlSession.connect("http://127.0.0.1:8080")
        self.addAsyncCleanup(session.close)

        state = "expired"
        self.assertEqual(await session.wrapper.get_playback("123"), {"songList": []})
        self.assertEqual(restored, 1)
        state = "logged_out"
        restore_available = False
        for identifier in ("123", "456"):
            with self.assertRaises(provider.ProviderError) as rejected:
                await session.wrapper.get_playback(identifier)
            self.assertEqual(rejected.exception.code, "authentication_required")
        self.assertEqual(restored, 2)


if __name__ == "__main__":
    unittest.main()
