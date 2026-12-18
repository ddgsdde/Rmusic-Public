"""R-Music source plugin backed by Gamdl 4.1 and a private Wrapper v2 1.x."""
from __future__ import annotations

import asyncio
import hashlib
from html import unescape
import json
import os
import re
import secrets
import shutil
import sys
import time
from collections import OrderedDict
from contextlib import AsyncExitStack
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import parse_qsl, urlencode, urlsplit

from assets import AAC_QUALITIES, EXPIRES, MAX_FILE, DownloadSlots, MediaStage, MediaTooLarge, MemoryStageFull, staging_size
from progressive import Playback, PlaybackBuffer

MANIFEST = json.loads(Path(__file__).with_name("manifest.json").read_text(encoding="utf-8"))
SOURCE = MANIFEST["id"]
QUALITIES = MANIFEST["quality_options"]
QUALITY_IDS = {item["id"] for item in QUALITIES}
QUALITY_ALIASES = MANIFEST["quality_aliases"]
ALAC_TIERS = {"alac-lossless": "ALAC · 标准无损", "alac-hires": "ALAC · 高解析无损"}
PAGE_SIZE = 25
QUALITY_CACHE_SECONDS = 90
DOWNLOAD_STALL_SECONDS = 45


class ProviderError(Exception):
    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code


def temporary_failure(error):
    from gamdl.api.exceptions import GamdlApiResponseError, GamdlTransportError

    return isinstance(error, GamdlTransportError) or (
        isinstance(error, GamdlApiResponseError) and error.status_code in (500, 502, 503, 504)
    )


async def retry_media_read(operation, *args, **kwargs):
    try:
        return await operation(*args, **kwargs)
    except Exception as error:
        if not temporary_failure(error):
            raise
        await asyncio.sleep(0.8)
    return await operation(*args, **kwargs)


def wrapper_identity(credentials):
    account = credentials.get("account_id")
    generation = credentials.get("session_generation")
    if not isinstance(account, str) or not re.fullmatch(r"[a-f0-9]{32}", account) or not generation:
        raise ProviderError("invalid_wrapper_response", "Wrapper 未返回有效的账号标识")
    return hashlib.sha256(f"wrapper-account\0{account}".encode()).hexdigest(), generation


@dataclass
class LoginChallenge:
    address: str
    session_id: str
    challenge_id: str

    def reply(self, error=None):
        return {"status": "verification_required", "session_id": self.session_id,
                "login_type": "apple_id", "error": error}


@dataclass
class SelectedRendition:
    expires: float
    song: object
    stream: object
    audio: dict
    playback: Playback | None = None

    async def staging_bytes(self):
        if self.playback is not None:
            return staging_size(self.playback.media_size)
        try:
            async with asyncio.timeout(5):
                manifest = await self.stream.get_manifest()
            segments = manifest.segments
            if not manifest.is_endlist or not segments:
                return None
            initializers = {(part.init_section.absolute_uri, part.init_section.byterange)
                            for part in segments if part.init_section}
            lengths = [part.byterange for part in segments] + [length for _, length in initializers]
            if all(lengths):
                return staging_size(sum(int(length.split("@", 1)[0]) for length in lengths))
            if self.stream.bitrate:
                return staging_size(int(sum(part.duration for part in segments) * self.stream.bitrate / 8))
        except Exception:
            # The download path can reopen a stale rendition or handle an unindexed one.
            return None


async def wrapper_login(address, endpoint, payload=None):
    import httpx
    from gamdl.api import WrapperApi

    async with httpx.AsyncClient(trust_env=False, timeout=38 if payload is not None else 8) as client:
        if endpoint == "login":
            info = await client.get(f"{address}/info")
            info.raise_for_status()
            WrapperApi.validate_info(info.json())
        url = f"{address}/session/{endpoint}"
        return await client.get(url) if payload is None else await client.post(url, json=payload)


def challenge_id(response):
    payload = response.json()
    value = payload.get("challenge_id")
    if payload.get("kind") != "two_factor" or not isinstance(value, str) or not value:
        raise ProviderError("invalid_wrapper_response", "Wrapper 未返回有效的两步验证请求")
    return value


def wrapper_address(address: str) -> str:
    address = address.strip().rstrip("/")
    parsed = urlsplit(address)
    if (parsed.scheme not in {"http", "https"} or not parsed.hostname or parsed.username
            or parsed.password or parsed.query or parsed.fragment):
        raise ProviderError("invalid_wrapper_address", "请填写可信的 Wrapper 私有 HTTP(S) 地址")
    return address


def text(row: dict, key: str) -> str:
    value = row.get(key)
    return value if isinstance(value, str) else ""


def integer(row: dict, key: str) -> int:
    value = row.get(key)
    return value if type(value) is int and value >= 0 else 0


def relationship(row: dict, name: str) -> list:
    return (row.get("relationships") or {}).get(name, {}).get("data") or []


def resource_rows(payload, name="data"):
    included = {(row["type"], row["id"]): row for row in payload.get("included") or []}
    result = []
    for row in payload.get(name) or []:
        relations = {}
        for key, relation in (row.get("relationships") or {}).items():
            entries = relation.get("data")
            if isinstance(entries, list):
                relations[key] = dict(relation, data=[included.get((item.get("type"), item.get("id")), item)
                                                     for item in entries])
        result.append(dict(row, relationships=(row.get("relationships") or {}) | relations))
    return result


def cover(attributes: dict) -> str | None:
    url = text(attributes.get("artwork") or {}, "url").replace("{w}", "640").replace("{h}", "640")
    parsed = urlsplit(url)
    return url if parsed.scheme == "https" and (parsed.hostname or "").endswith(".mzstatic.com") else None


def numeric_id(value) -> bool:
    return isinstance(value, str) and 1 <= len(value) <= 32 and value.isascii() and value.isdecimal()


def song_id(track_id: str) -> str:
    prefix, separator, value = track_id.partition(":")
    if prefix != SOURCE or not separator or not numeric_id(value):
        raise ProviderError("not_found", "无效的 Apple Music 目录曲目")
    return value


def track(row: dict) -> dict | None:
    """Map official catalog and library resources onto stable catalog IDs."""
    if row.get("type") == "library-songs":
        catalog = next((item for item in relationship(row, "catalog") if item.get("type") == "songs"), None)
        if catalog and catalog.get("attributes"):
            return track(catalog)
        values = row.get("attributes") or {}
        raw_id = values.get("playParams", {}).get("catalogId") or (catalog or {}).get("id")
    elif row.get("type") == "songs":
        values, raw_id = row.get("attributes") or {}, row.get("id")
    else:
        return None
    if not numeric_id(raw_id) or not text(values, "name"):
        return None
    key = f"{SOURCE}:{raw_id}"
    performers = relationship(row, "artists")
    credits = [{"id": item["id"], "name": name} for item in performers if numeric_id(item.get("id"))
               if (name := text(item.get("attributes") or {}, "name"))]
    albums = relationship(row, "albums")
    first_album = next((album for album in albums if numeric_id(album.get("id"))), {})
    album_values = first_album.get("attributes") or {}
    artist = text(values, "artistName").strip()
    performer_ids = [item["id"] for item in performers if numeric_id(item.get("id"))]
    if 1 < len(performer_ids) and len(credits) < len(performer_ids):
        for separator in (r"\s+/\s+", r",\s+|\s+&\s+", r"\s+、\s+|、"):
            names = re.split(separator, artist)
            if len(names) == len(performer_ids) and all(name.strip() for name in names):
                names_by_id = {item["id"]: item["name"] for item in credits}
                credits = [{"id": key, "name": names_by_id.get(key, name.strip())} for key, name in zip(performer_ids, names)]
                break
    if len(credits) != len(performer_ids):
        credits = []
    if credits:
        portraits = {item["id"]: image for item in performers if numeric_id(item.get("id"))
                     if (image := cover(item.get("attributes") or {}))}
        for person in credits:
            if person["id"] in portraits:
                person["image_url"] = portraits[person["id"]]
        artist = " / ".join(item["name"] for item in credits)
    elif not artist or artist.lower() in {"unknown artist", "未知艺术家"}:
        artist = " / ".join(item["name"] for item in credits) or text(album_values, "artistName").strip()
    identifiers = {}
    isrc = text(values, "isrc").replace("-", "").upper()
    if re.fullmatch(r"[A-Z]{2}[A-Z0-9]{3}[0-9]{7}", isrc):
        identifiers["isrc"] = isrc
    upc = text(album_values, "upc")
    if re.fullmatch(r"[0-9]{8,14}", upc):
        identifiers["barcode"] = upc
    data = {"identifiers": identifiers, "release_date": text(values, "releaseDate"),
            "artist_ids": performer_ids,
            "artist_credits": credits}
    if first_album:
        data["release_id"] = first_album["id"]
    else:
        link = urlsplit(text(values, "url"))
        parts = link.path.strip("/").split("/")
        if link.hostname == "music.apple.com" and len(parts) >= 3 and parts[1] == "album" and numeric_id(parts[-1]):
            data["release_id"] = parts[-1]
    traits = values.get("audioTraits") or []
    if "hi-res-lossless" in traits or "lossless" in traits:
        data["quality_hint"] = {"label": "Hi-Res Lossless" if "hi-res-lossless" in traits else "Lossless",
                                "quality": "alac", "verified": False}
    elif "lossy-stereo" in traits:
        data["quality_hint"] = {"label": "AAC", "quality": "aac", "verified": False}
    genres = values.get("genreNames") or []
    if genres and isinstance(genres[0], str):
        data["genre"] = genres[0]
    return {
        "id": key, "source": SOURCE, "recording_id": key,
        "title": text(values, "name"), "artist": artist,
        "album": text(values, "albumName"), "album_artist": text(album_values, "artistName").strip() or artist,
        "duration": integer(values, "durationInMillis") / 1000,
        "track_number": integer(values, "trackNumber"), "disc_number": integer(values, "discNumber"),
        "format": "unknown", "sample_rate": 0, "bit_depth": 0, "channels": 0, "bitrate": 0,
        "cover_url": cover(values), "available": True, "created_at": 0, "provider_data": data,
    }


def tracks(rows: list) -> list:
    return [item for row in rows if (item := track(row)) is not None]


def pagination(page):
    return {"limit": PAGE_SIZE, "offset": (page - 1) * PAGE_SIZE}


def playlist(row):
    values = row.get("attributes") or {}
    kind = "created" if values.get("canEdit") is True else "collected"
    writable = kind == "created" and row["id"].startswith("p.")
    return {"id": row["id"], "name": text(values, "name"), "kind": kind, "source": SOURCE,
            "track_count": integer(values, "trackCount"), "track_count_known": type(values.get("trackCount")) is int,
            "cover_url": cover(values), "writable": writable,
            "write_capabilities": ["add"] if writable else []}


def album_card(row):
    values = row.get("attributes") or {}
    return {"source": SOURCE, "release_id": row["id"], "title": text(values, "name"),
            "artist": text(values, "artistName"), "track_count": integer(values, "trackCount"),
            "cover_url": cover(values), "release_date": text(values, "releaseDate")}


def normalized(value):
    return "".join(value.casefold().split())


def catalog_artist(credits, identity, name):
    if identity:
        matches = [credit for credit in credits if credit["id"] == identity]
    elif len(credits) == 1:
        return credits[0]
    else:
        matches = [credit for credit in credits if name and normalized(credit["name"]) == normalized(name)]
    return matches[0] if len(matches) == 1 else None


class ArtistAliases:
    """Unify Apple catalogue identities only when two credited recordings agree."""

    def __init__(self, path):
        self.path = path
        self.revision = None
        self.checked = OrderedDict()
        self.refresh()

    def refresh(self):
        try:
            stat = self.path.stat()
            revision = (stat.st_ino, stat.st_mtime_ns)
            if revision != self.revision:
                self.groups = json.loads(self.path.read_text(encoding="utf-8"))
                self.revision = revision
        except (FileNotFoundError, ValueError):
            self.groups = {}
            self.revision = None

    def remember(self, storefront, identity, members):
        self.path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        # Online catalog and interactive RPC workers share one alias file.
        with self.path.with_suffix(".lock").open("a+b") as lock:
            if os.name == "nt":
                import msvcrt
                lock.seek(0)
                msvcrt.locking(lock.fileno(), msvcrt.LK_LOCK, 1)
            else:
                import fcntl
                fcntl.flock(lock.fileno(), fcntl.LOCK_EX)
            self.refresh()
            if len(self.group(storefront, identity)[1]) > 1:
                return
            self.groups.setdefault(storefront, {})[identity] = members
            pending = self.path.with_suffix(".new")
            pending.write_text(json.dumps(self.groups, ensure_ascii=False), encoding="utf-8")
            pending.replace(self.path)

    def group(self, storefront, identity):
        for canonical, members in self.groups.get(storefront, {}).items():
            if identity in members:
                return canonical, members
        return identity, [identity]

    def normalize_track(self, storefront, item):
        data = item["provider_data"]
        credits = {}
        for artist in data["artist_credits"]:
            canonical, _ = self.group(storefront, artist["id"])
            credits.setdefault(canonical, {**artist, "id": canonical})
        if len(credits) < len(data["artist_credits"]):
            item["artist"] = " / ".join(credit["name"] for credit in credits.values())
        data["artist_credits"] = list(credits.values())
        data["artist_ids"] = list(dict.fromkeys(self.group(storefront, key)[0] for key in data["artist_ids"]))
        return item

    async def discover(self, api, identity, name):
        if not name or len(self.group(api.storefront, identity)[1]) > 1:
            return
        key = (api.storefront, identity)
        if self.checked.get(key, 0) > time.monotonic():
            return
        root = f"/v1/catalog/{api.storefront}"
        query = urlencode({"term": name, "types": "artists", "limit": 8})
        response = await api.get_extended_api_data(f"{root}/search?{query}")
        hits = ((response.get("results") or {}).get("artists") or {}).get("data") or []
        candidates = list(dict.fromkeys(row["id"] for row in hits
            if row.get("type") == "artists" and numeric_id(row.get("id"))
            and row["id"] != identity and normalized(text(row.get("attributes") or {}, "name")) == normalized(name)
            and len(self.group(api.storefront, row["id"])[1]) == 1))[:4]
        if candidates:
            query = urlencode({"limit": PAGE_SIZE, "include[songs]": "artists"})

            async def credits(artist):
                content = await api.get_extended_api_data(f"{root}/artists/{artist}/view/top-songs?{query}")
                result = {}
                for item in tracks(resource_rows(content)):
                    data = item["provider_data"]
                    if (code := data["identifiers"].get("isrc")) and item["duration"] > 0 and artist in data["artist_ids"]:
                        result[code] = normalized(item["title"]), item["duration"], set(data["artist_ids"])
                return result

            records = await asyncio.gather(*(credits(artist) for artist in [identity, *candidates]), return_exceptions=True)
            own = records[0]
            if isinstance(own, Exception):
                return
            verified = [(identity, len(own))]
            for candidate, other in zip(candidates, records[1:]):
                if isinstance(other, Exception):
                    continue
                if any({identity, candidate} <= ids for _, _, ids in [*own.values(), *other.values()]):
                    continue
                common = sum(own[code][0] == other[code][0] and abs(own[code][1] - other[code][1]) <= 2
                             for code in own.keys() & other.keys())
                if common >= 2:
                    verified.append((candidate, len(other)))
            if len(verified) > 1:
                # Preserve the requested ID for existing library links and browse the richer profile first.
                members = [artist for artist, _ in sorted(verified, key=lambda row: (-row[1], int(row[0])))]
                self.remember(api.storefront, identity, members)
        self.checked[key] = time.monotonic() + 86400
        self.checked.move_to_end(key)
        if len(self.checked) > 256:
            self.checked.popitem(last=False)


def same_edition(seed, candidate):
    return (all(normalized(seed.get(key) or "") and normalized(seed[key]) == normalized(candidate[key])
                for key in ("title", "artist", "album"))
            and seed.get("duration", 0) > 0 and abs(seed["duration"] - candidate["duration"]) <= 2
            and all(not seed.get(key) or not candidate[key] or seed[key] == candidate[key]
                    for key in ("track_number", "disc_number")))


class GamdlSession:
    def __init__(self, stack: AsyncExitStack, wrapper, api, context: str, downloads=None, generation=None):
        self.stack = stack
        self.wrapper = wrapper
        self.api = api
        self.context = context
        self.generation = generation
        self.download_slots = downloads if downloads is not None else DownloadSlots()
        self.discovered = OrderedDict()
        self.selected = OrderedDict()
        self.fragments = PlaybackBuffer()

    @classmethod
    async def connect(cls, address: str):
        try:
            import httpx
            from gamdl import __version__
            from gamdl.api import AppleMusicApi, WrapperApi
            from gamdl.api.exceptions import GamdlAuthenticationError, GamdlApiResponseError
            from gamdl.transport.private import ApiHttpClient
        except ImportError:
            raise ProviderError("dependency_missing", "请在 Apple Music 插件环境安装 Gamdl 4.1.2") from None
        if __version__ != "4.1.2":
            raise ProviderError("dependency_version", "此插件需要 Gamdl 4.1.2")

        recovery_lock = asyncio.Lock()
        recovery_version = 0
        recovery_after = 0.0

        class PlaybackWrapper(WrapperApi):
            async def playback_read(self, operation, *args):
                nonlocal recovery_version, recovery_after
                version = recovery_version
                try:
                    return await retry_media_read(operation, *args)
                except GamdlAuthenticationError:
                    pass
                async with recovery_lock:
                    if version == recovery_version:
                        if time.monotonic() < recovery_after:
                            raise ProviderError("authentication_required", "Apple Music 播放会话已失效，请重新登录")
                        try:
                            state = await self.get_session(self.http, self.base_url)
                            if state.get("state") in ("logged_out", "expired"):
                                state = await self.http.request_json(
                                    "POST", f"{self.base_url}/session/restore", operation="wrapper_restore",
                                )
                            if state.get("state") != "authenticated":
                                raise ProviderError("authentication_required", "Apple Music 播放会话已失效，请重新登录")
                        except GamdlAuthenticationError as error:
                            recovery_after = time.monotonic() + 15
                            raise ProviderError("authentication_required", "Apple Music 播放会话已失效，请重新登录") from error
                        except GamdlApiResponseError as error:
                            if error.status_code != 404:
                                raise
                            recovery_after = time.monotonic() + 15
                            raise ProviderError("authentication_required", "Apple Music 播放会话已失效，请重新登录") from error
                        recovery_version += 1
                return await retry_media_read(operation, *args)

            async def get_playback(self, media_id):
                return await self.playback_read(super().get_playback, media_id)

            async def get_context(self, media_id, key_uri):
                return await self.playback_read(super().get_context, media_id, key_uri)

        stack = AsyncExitStack()
        downloads = DownloadSlots()
        wrapper_url = httpx.URL(address)

        async def observe_wrapper(response):
            url = response.request.url
            if response.status_code == 503 and (url.scheme, url.host, url.port) == (
                wrapper_url.scheme, wrapper_url.host, wrapper_url.port
            ):
                downloads.busy()

        try:
            client = await stack.enter_async_context(httpx.AsyncClient(trust_env=False, timeout=8))
            client.event_hooks["response"].append(observe_wrapper)
            discovery = ApiHttpClient("wrapper", client=client, retries=0)
            info = await discovery.request_json("GET", f"{address}/info", operation="wrapper_info")
            WrapperApi.validate_info(info)
            if "managed_recovery_v1" in info.get("features", []):
                worker_client = await stack.enter_async_context(httpx.AsyncClient(
                    trust_env=False, timeout=httpx.Timeout(39, connect=3),
                    event_hooks={"response": [observe_wrapper]},
                ))
                http = ApiHttpClient("wrapper", client=worker_client, retries=0)
                wrapper = await stack.enter_async_context(WrapperApi(http, address, session={},
                                                                     architecture=info["architecture"]))
                credentials = await wrapper.get_credentials()
                context, generation = wrapper_identity(credentials)
            else:
                wrapper = await stack.enter_async_context(await retry_media_read(
                    PlaybackWrapper.create, base_url=address, client=client,
                ))
                credentials = await retry_media_read(wrapper.get_credentials)
                account = credentials.get("dsid") or credentials["music_user_token"]
                context = hashlib.sha256(f"{address}\0{account}".encode()).hexdigest()
                generation = None
            api = await stack.enter_async_context(await retry_media_read(AppleMusicApi.create,
                token=credentials["dev_token"], media_user_token=credentials["music_user_token"], client=client,
            ))
            if not api.active_subscription:
                raise ProviderError("subscription_required", "Wrapper 会话没有可用的 Apple Music 订阅")
            return cls(stack, wrapper, api, context, downloads, generation)
        except BaseException:
            await stack.aclose()
            raise

    async def close(self):
        await self.stack.aclose()

    async def authenticated(self) -> bool:
        args = (self.wrapper.http, self.wrapper.base_url)
        if self.generation is None:
            status = await retry_media_read(self.wrapper.get_session, *args)
            return status.get("state") == "authenticated"
        status = await self.wrapper.get_session(*args)
        if status.get("state") != "authenticated":
            return False
        context, generation = wrapper_identity(status)
        if context != self.context:
            return False
        if generation != self.generation:
            from gamdl.api import AppleMusicApi

            credentials = await self.wrapper.get_credentials()
            context, generation = wrapper_identity(credentials)
            if context != self.context:
                return False
            api = await AppleMusicApi.create(token=credentials["dev_token"],
                                             media_user_token=credentials["music_user_token"],
                                             client=self.api.http.client)
            await self.api.aclose()
            self.api = await self.stack.enter_async_context(api)
            self.generation = generation
        return self.api.active_subscription

    async def append_playlist(self, playlist_id, identifiers):
        credentials = self.api.credentials
        if not credentials.media_user_token:
            raise ProviderError("authentication_required", "请重新登录 Apple Music")
        response = await self.api.http.client.post(
            f"https://api.music.apple.com/v1/me/library/playlists/{playlist_id}/tracks",
            headers={"Authorization": f"Bearer {credentials.developer_token}",
                     "Music-User-Token": credentials.media_user_token},
            json={"data": [{"id": identifier, "type": "songs"} for identifier in identifiers]},
        )
        response.raise_for_status()

    async def lyrics(self, identifier: str) -> dict:
        from gamdl.media import Song
        song = Song(identifier, api=self.api)
        lyrics = await song.get_lyrics(syllable=True)
        if not lyrics:
            lyrics = await song.get_lyrics()
        document = {"format": "plain", "text": "", "source": SOURCE, "offset_ms": 0}
        if lyrics:
            enhanced = lyrics.is_synced and lyrics.is_syllable_synced
            content = lyrics.to_lrc(enhanced=enhanced) if lyrics.is_synced else lyrics.to_plain_text()
            result = dict(document, format="enhanced_lrc" if enhanced else "lrc" if lyrics.is_synced else "plain",
                          text=content)
            if enhanced:
                word_timing = []
                for line in lyrics.lines:
                    words = [{"time": part.start / 1000, "duration": (part.end - part.start) / 1000, "text": part.text}
                             for part in line.segments if part.start is not None and part.end is not None
                             and 0 <= part.start <= part.end and part.text]
                    if words and line.start is not None and line.start >= 0:
                        word_timing.append({"time": line.start / 1000, "text": line.text, "words": words})
                if word_timing:
                    result["word_timing"] = word_timing
            if len(json.dumps(result, ensure_ascii=False).encode("utf-8")) <= 1024 * 1024:
                return result
        return document

    async def audio_options(self, identifier: str):
        from gamdl.media import Song, SongCodec
        from gamdl.media.song.stream import parse_alac_audio_group
        from gamdl.media.exceptions import StreamNotAvailableError

        entry = self.discovered.get(identifier)
        if entry and entry[0] > time.monotonic():
            self.discovered.move_to_end(identifier)
            return entry[1:]
        song = Song(identifier, api=self.api)
        items = []
        for identifier_value, label in ALAC_TIERS.items():
            codec = SongCodec(identifier_value)
            try:
                stream = await song.get_stream(codec=codec, wrapper_api=self.wrapper)
            except StreamNotAvailableError:
                continue
            if getattr(stream, "codec", None) != codec:
                continue
            quality = {"id": identifier_value, "label": label, "format": "alac"}
            if parsed := parse_alac_audio_group(getattr(stream, "audio_group", None)):
                rate, bits = parsed
                quality.update(sample_rate=rate, bit_depth=bits,
                               label=f"{label} · {bits} bit / {rate / 1000:g} kHz")
            items.append(quality)
        default = None
        if items:
            stream = await song.get_stream(codec=SongCodec.ALAC, wrapper_api=self.wrapper)
            default = {"id": stream.codec.value}
            if parsed := parse_alac_audio_group(stream.audio_group):
                default.update(sample_rate=parsed[0], bit_depth=parsed[1])
        else:
            try:
                stream = await song.get_stream(codec_priority=tuple(map(SongCodec, AAC_QUALITIES)), wrapper_api=self.wrapper)
            except StreamNotAvailableError:
                pass
            else:
                if stream.codec.value in AAC_QUALITIES:
                    default = {"id": stream.codec.value}
                    items.append(dict(default, label="AAC · 有损回退", format="aac", bitrate=stream.bitrate))
        self.discovered[identifier] = (time.monotonic() + QUALITY_CACHE_SECONDS, song, items, default)
        self.discovered.move_to_end(identifier)
        if len(self.discovered) > 32:
            self.discovered.popitem(last=False)
        return song, items, default

    async def equivalent_songs(self, identifier, *, include=None):
        params = {"filter[equivalents]": identifier}
        if include:
            params["include"] = include
        query = urlencode(params)
        return await retry_media_read(
            self.api.get_extended_api_data, f"/v1/catalog/{self.api.storefront}/songs?{query}",
        )

    async def rendition(self, identifier, quality, catalog_quality=None):
        from gamdl.api.exceptions import GamdlApiResponseError

        quality = QUALITY_ALIASES.get(quality, quality)
        key = (identifier, quality)
        entry = self.selected.get(key)
        if entry and entry.expires > time.monotonic():
            self.selected.move_to_end(key)
            return entry
        try:
            entry = await self.select_rendition(identifier, quality, catalog_quality)
        except GamdlApiResponseError as error:
            if error.service != "apple_music" or error.status_code != 404:
                raise
            # Resolve the missing ID in the listener's storefront without changing playlist entries.
            result = await self.equivalent_songs(identifier)
            equivalent = next((item["id"] for item in result.get("data") or []
                               if numeric_id(item.get("id")) and item["id"] != identifier), None)
            if equivalent is None:
                raise ProviderError("not_found", "Apple Music 当前地区没有这首歌的可播放版本") from error
            entry = await self.select_rendition(equivalent, quality, None)
        self.selected[key] = entry
        self.selected.move_to_end(key)
        if len(self.selected) > 32:
            self.selected.popitem(last=False)
        return entry

    async def select_rendition(self, identifier, quality, catalog_quality):
        from gamdl.media import Song, SongCodec, StreamOrigin
        from gamdl.media.exceptions import StreamNotAvailableError
        from gamdl.media.song.stream import SongStreamResolver, parse_alac_audio_group

        song = Song(identifier, api=self.api)
        lossy_only = catalog_quality == "AAC"
        if not catalog_quality:
            traits = (await retry_media_read(song.get_metadata)).get("attributes", {}).get("audioTraits") or []
            lossy_only = "lossy-stereo" in traits and not {"lossless", "hi-res-lossless"}.intersection(traits)
        resolver = SongStreamResolver(song, wrapper_api=self.wrapper)
        codec = SongCodec.ALAC_LOSSLESS if quality == "alac-lossless" else SongCodec.ALAC
        if lossy_only and codec == SongCodec.ALAC_LOSSLESS:
            raise ProviderError("quality_unavailable", "Apple Music 当前发行版仅提供有损音源，当前设置仅允许标准无损")

        def rank(stream):
            spec = parse_alac_audio_group(stream.audio_group)
            return (*(spec or (0, 0)), stream.bitrate or 0)

        stream = None
        if not lossy_only:
            variants = await resolver.get_hls_streams(origin=StreamOrigin.WRAPPER_HLS)
            target = codec
            if codec == SongCodec.ALAC:
                target = SongCodec.ALAC_HIRES
                if catalog_quality == "Lossless" and not any(item.codec == target for item in variants):
                    target = SongCodec.ALAC_LOSSLESS
            candidates = [variant for variant in variants if variant.codec == target]
            try:
                stream = (max(candidates, key=rank if codec == SongCodec.ALAC else lambda item: item.bitrate or 0)
                          if candidates else await retry_media_read(resolver.get_stream, codec=codec))
            except StreamNotAvailableError:
                pass
            allowed = (*ALAC_TIERS,) if codec == SongCodec.ALAC else (codec.value,)
            if stream is not None and stream.codec.value not in allowed:
                stream = None
        try:
            if stream is None and codec == SongCodec.ALAC:
                stream = await retry_media_read(resolver.get_stream, codec_priority=tuple(map(SongCodec, AAC_QUALITIES)))
                if stream.codec.value not in AAC_QUALITIES:
                    stream = None
        except StreamNotAvailableError:
            pass
        if stream is None:
            message = "这首歌没有标准无损音源" if codec == SongCodec.ALAC_LOSSLESS else "这首歌没有可用的 ALAC 或 AAC 音源"
            raise ProviderError("quality_unavailable", message)
        attributes = {"quality": stream.codec.value}
        if stream.codec.value in ALAC_TIERS:
            attributes["song_id"] = identifier
        if parsed := parse_alac_audio_group(getattr(stream, "audio_group", None)):
            attributes.update(sample_rate=parsed[0], bit_depth=parsed[1])
        return SelectedRendition(time.monotonic() + QUALITY_CACHE_SECONDS, song, stream, attributes)

    async def playback(self, identifier, quality, catalog_quality=None):
        entry = await self.rendition(identifier, quality, catalog_quality)
        if entry.audio["quality"] in AAC_QUALITIES:
            return None, entry.audio
        try:
            if entry.playback is None:
                args = (entry.stream, self.wrapper, MAX_FILE, self.fragments)
                entry.playback = (await Playback.prepare(*args) if self.generation is not None
                                  else await retry_media_read(Playback.prepare, *args))
            return entry.playback, entry.audio
        except Exception:
            self.selected.pop((identifier, QUALITY_ALIASES.get(quality, quality)), None)
            raise

    async def download(self, selected: SelectedRendition, output: Path, memory_limit=0):
        from gamdl.download import Downloader

        downloader = Downloader(wrapper_api=self.wrapper, concurrency=2, temp_path=output.parent)
        loop = asyncio.get_running_loop()
        try:
            for attempt in range(2):
                emitted = 0
                deadline = asyncio.timeout(DOWNLOAD_STALL_SECONDS)

                def report(progress):
                    nonlocal emitted
                    stream = progress.stream
                    if max(stream.total_bytes or 0, stream.emitted_bytes) > MAX_FILE:
                        raise MediaTooLarge("Original exceeds the staging size limit")
                    if memory_limit and staging_size(max(stream.total_bytes or 0, stream.emitted_bytes)) > memory_limit:
                        raise MemoryStageFull("Original and remux exceed the reserved workspace")
                    if stream.emitted_bytes > emitted:
                        emitted = stream.emitted_bytes
                        deadline.reschedule(loop.time() + DOWNLOAD_STALL_SECONDS)

                try:
                    async with deadline:
                        await downloader.download(
                            selected.song, output, codec=selected.stream.codec, tag=True,
                            include_cover=True, progress_callback=report,
                        )
                    return
                except Exception as error:
                    if attempt or not (deadline.expired() or temporary_failure(error)):
                        raise
                    output.unlink(missing_ok=True)
                    await asyncio.sleep(0.8)
        except Exception:
            self.discovered.pop(selected.song.id, None)
            for key, entry in list(self.selected.items()):
                if entry is selected:
                    del self.selected[key]
            raise


class Connector:
    def __init__(self, data: Path, connect=GamdlSession.connect):
        self.data = data
        self.config = data / "connection.json"
        self.artist_aliases = ArtistAliases(data / "artist-aliases.json")
        # The RPC worker owns this directory. A cancelled worker can leave staged files.
        self.staging = data / "staged-media"
        self.connect = connect
        self.session = None
        self.media: MediaStage | None = None
        self.challenge: LoginChallenge | None = None
        self.playlist_counts = OrderedDict()
        self.discographies = OrderedDict()
        self.count_jobs = {}
        self.count_limit = asyncio.Semaphore(2)

    def address(self):
        try:
            return json.loads(self.config.read_text(encoding="utf-8"))["address"]
        except FileNotFoundError:
            return None

    async def connected(self):
        if self.challenge:
            raise ProviderError("login_pending", "请先完成 Apple ID 的两步验证")
        if self.session is None:
            address = self.address()
            if not address:
                raise ProviderError("authentication_required", "请先连接已登录的 Wrapper")
            self.session = await self.connect(address)
        return self.session

    async def close(self):
        for job in self.count_jobs.values():
            job.cancel()
        await asyncio.gather(*self.count_jobs.values(), return_exceptions=True)
        self.count_jobs.clear()
        self.playlist_counts.clear()
        self.discographies.clear()
        if self.media:
            await self.media.close()
            self.media = None
        if self.session:
            await self.session.close()
            self.session = None

    async def health(self, _params):
        if self.challenge:
            return {"status": "ready", "authenticated": False, "login_pending": True, "account_context": "anonymous"}
        if not self.address():
            return {"status": "ready", "authenticated": False, "account_context": "anonymous"}
        try:
            session = await self.connected()
            if not await session.authenticated():
                await self.close()
                return {"status": "unavailable", "authenticated": False, "account_context": "anonymous"}
        except Exception as error:
            if _params.get("verify_authentication") or error_response(error)["code"] != "authentication_required":
                raise
            return {"status": "unavailable", "authenticated": False, "account_context": "anonymous"}
        return {"status": "ready", "authenticated": True, "account_context": session.context}

    async def login_start(self, params):
        credentials = params.get("credentials") or {}
        address = wrapper_address(credentials.get("address", ""))
        if self.challenge:
            state = await self.login_poll({"session_id": self.challenge.session_id})
            if state["status"] == "verification_required":
                if self.challenge.address == address and params.get("type") == "apple_id":
                    return state
                raise ProviderError("login_pending", "请先完成或取消当前的两步验证")
        if params.get("type") != "apple_id":
            return await self.bind(address, "wrapper")
        reply = await wrapper_login(address, "login", {
            "username": credentials.get("username", "").strip(), "password": credentials.get("password", ""),
        })
        if reply.status_code == 503:
            pending = await wrapper_login(address, "challenge")
            if pending.status_code == 202:
                reply = pending
        if reply.status_code == 202:
            self.challenge = LoginChallenge(address, secrets.token_urlsafe(24), challenge_id(reply))
            return self.challenge.reply()
        if reply.status_code == 200:
            return await self.bind(address, "apple_id")
        if reply.status_code in (400, 401, 403):
            raise ProviderError("authentication_refused", "Apple ID 登录失败，请检查账号和密码")
        reply.raise_for_status()
        raise ProviderError("invalid_wrapper_response", "Wrapper 返回了未知的登录状态")

    async def login_poll(self, params):
        if self.challenge and self.challenge.session_id == params["session_id"]:
            reply = await wrapper_login(self.challenge.address, "challenge")
            if reply.status_code == 202 and self.challenge.challenge_id == challenge_id(reply):
                return self.challenge.reply()
            if reply.status_code != 404:
                reply.raise_for_status()
            self.challenge = None
        return {"status": "expired", "login_type": "apple_id", "error": "验证会话已失效，请重新登录"}

    async def login_challenge(self, params):
        pending = self.challenge
        if not pending or pending.session_id != params["session_id"]:
            return {"status": "expired", "login_type": "apple_id", "error": "验证会话已失效，请重新登录"}
        code = params.get("code")
        if not isinstance(code, str) or (code and not re.fullmatch(r"[0-9]{6}", code)):
            raise ProviderError("invalid_code", "请输入六位数字验证码")
        reply = await wrapper_login(pending.address, "challenge", {"challenge_id": pending.challenge_id, "code": code})
        if not code and reply.status_code in (200, 400, 404, 409, 410):
            self.challenge = None
            return {"status": "cancelled", "login_type": "apple_id"}
        if reply.status_code == 202:
            pending.challenge_id = challenge_id(reply)
            return pending.reply("请使用 Apple 设备收到的新验证码")
        if reply.status_code == 200:
            self.challenge = None
            return await self.bind(pending.address, "apple_id")
        if reply.status_code in (400, 401, 403, 404, 409, 410, 422):
            self.challenge = None
            return {"status": "refused", "login_type": "apple_id", "error": "验证码无效或已过期，请重新登录"}
        reply.raise_for_status()
        raise ProviderError("invalid_wrapper_response", "Wrapper 返回了未知的验证状态")

    async def bind(self, address, login_type):
        session = await self.connect(address)
        try:
            self.data.mkdir(mode=0o700, parents=True, exist_ok=True)
            pending = self.config.with_suffix(".new")
            with os.fdopen(os.open(pending, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as handle:
                json.dump({"address": address}, handle)
            pending.replace(self.config)
            await self.close()
        except BaseException:
            await session.close()
            raise
        self.session = session
        self.challenge = None
        return {"status": "authenticated", "login_type": login_type}

    async def logout(self, _params):
        if self.challenge:
            await self.login_challenge({"session_id": self.challenge.session_id, "code": ""})
        await self.close()
        self.config.unlink(missing_ok=True)
        return await self.health({})

    async def learn_artist_aliases(self, api, identity, name, timeout=8):
        # Catalogue discovery is optional when Apple is slow or offline. Normal browsing can continue.
        try:
            await asyncio.wait_for(self.artist_aliases.discover(api, identity, name), timeout)
        except Exception:
            pass

    def catalog_tracks(self, api, rows):
        return [self.artist_aliases.normalize_track(api.storefront, item) for item in tracks(rows)]

    @staticmethod
    def artist_request_track(item, requested, canonical):
        # Existing callers may still validate the previous provider ID on this artist page.
        if requested == canonical:
            return item
        data = item["provider_data"]
        return {**item, "provider_data": {**data, "artist_ids": [*data["artist_ids"], requested]}}

    async def search(self, params):
        term = params.get("query", "").strip()
        if not term:
            return {"items": [], "total": 0}
        api = (await self.connected()).api
        query = urlencode({"term": term, "types": "songs,artists", "limit": PAGE_SIZE, "include[songs]": "artists,albums"})
        payload = await api.get_extended_api_data(f"/v1/catalog/{api.storefront}/search?{query}")
        result = (payload.get("results") or {}).get("songs") or {}
        rows = resource_rows(result | {"included": payload.get("included") or result.get("included") or []})
        items = self.catalog_tracks(api, rows)
        artists = {artist["id"]: artist["name"] for item in items for artist in item["provider_data"]["artist_credits"]
                   if normalized(artist["name"]) == normalized(term)}
        if len(artists) > 1:
            identity = next(iter(artists))
            await self.learn_artist_aliases(api, identity, artists[identity], timeout=5)
            items = [self.artist_aliases.normalize_track(api.storefront, item) for item in items]
        # Use the same response for visible search cards. Never infer a portrait by name.
        matches = ((payload.get("results") or {}).get("artists") or {}).get("data") or []
        portraits = {row["id"]: image for row in matches
                     if row.get("type") == "artists" and numeric_id(row.get("id"))
                     if (image := cover(row.get("attributes") or {}))}
        for item in items:
            for person in item["provider_data"]["artist_credits"]:
                if person["id"] in portraits:
                    person.setdefault("image_url", portraits[person["id"]])
        return {"items": items, "total": len(items)}

    async def track_lookup(self, params):
        from gamdl.api.exceptions import GamdlApiResponseError

        track_id = params["track_id"]
        identifier = song_id(track_id)
        session = await self.connected()
        api = session.api
        try:
            result = await api.get_song(identifier, include="artists,albums")
        except GamdlApiResponseError as error:
            if error.service != "apple_music" or error.status_code != 404:
                raise
        else:
            found = next((row for row in self.catalog_tracks(api, resource_rows(result)) if row["id"] == track_id), None)
            if found:
                return {"track": found}

        result = await session.equivalent_songs(identifier, include="artists,albums")
        equivalent = next(iter(self.catalog_tracks(api, resource_rows(result))), None)
        if equivalent is None:
            raise ProviderError("not_found", "Apple Music 当前地区没有这首歌的可播放版本")
        return {"track": {**equivalent, "id": track_id, "recording_id": track_id}}

    async def catalog_anchor(self, seed):
        if seed.get("source") == SOURCE:
            return (await self.track_lookup({"track_id": seed["id"]}))["track"]
        metadata = seed.get("provider_data") or {}
        cached = metadata.get("cached_from") or {}
        if seed.get("source") == "local" and cached.get("source") == SOURCE:
            original = cached.get("track_id")
            if isinstance(original, str) and original.startswith(f"{SOURCE}:") and numeric_id(original.split(":", 1)[1]):
                candidate = (await self.track_lookup({"track_id": original}))["track"]
                if same_edition(seed, candidate):
                    return candidate
        isrc = text(metadata.get("identifiers") or {}, "isrc")
        if not all(seed.get(key) for key in ("title", "artist", "album", "duration")):
            return None
        api = (await self.connected()).api
        if re.fullmatch(r"[A-Z]{2}[A-Z0-9]{3}[0-9]{7}", isrc):
            payload = await api.get_songs_by_isrc(isrc)
            rows = tracks(payload.get("data") or [])
        else:
            rows = (await self.search({"query": f"{seed['title']} {seed['artist']}"}))["items"]
        matches = {item["id"] for item in rows if same_edition(seed, item)}
        if len(matches) == 1:
            return (await self.track_lookup({"track_id": matches.pop()}))["track"]
        return None

    async def artist_profile(self, params):
        identity = params.get("artist_id")
        if not identity:
            anchor = await self.catalog_anchor(params["track"])
            if anchor:
                credit = catalog_artist(anchor["provider_data"]["artist_credits"], None, params.get("artist_name"))
                identity = credit["id"] if credit else None
        if not numeric_id(identity):
            return {"source": SOURCE, "matched": False}
        api = (await self.connected()).api
        _, members = self.artist_aliases.group(api.storefront, identity)
        primary = members[0]
        result = await api.get_extended_api_data(f"/v1/catalog/{api.storefront}/artists/{primary}")
        row = next((row for row in result.get("data") or [] if row.get("id") == primary), None)
        if not row or not cover(row.get("attributes") or {}):
            await self.learn_artist_aliases(api, identity, params.get("artist_name"), timeout=1)
            _, members = self.artist_aliases.group(api.storefront, identity)
            if members[0] != primary:
                result = await api.get_extended_api_data(f"/v1/catalog/{api.storefront}/artists/{members[0]}")
                row = next((r for r in result.get("data") or [] if r.get("id") == members[0]), row)
        if not row:
            return {"source": SOURCE, "matched": False}
        info = row.get("attributes") or {}
        notes = info.get("editorialNotes") or {}
        desc = text(notes, "standard") or text(notes, "short")
        desc = unescape(re.sub(r"<[^>]*>", "", re.sub(r"<br\s*/?>", "\n", desc, flags=re.I))).strip()
        return {"source": SOURCE, "matched": True, "id": identity,
                "image_url": cover(info), "description": desc, "url": text(info, "url")}

    async def metadata(self, params):
        anchor = await self.catalog_anchor(params.get("track") or {})
        if not anchor:
            return {"matched": False, "source": SOURCE}
        data = anchor["provider_data"]
        return {"matched": True, "source": SOURCE, "track": anchor, "artists": data["artist_credits"],
                "background": {"release_date": data["release_date"], "genre": data.get("genre")}}

    async def album_catalog(self, params):
        release_id, page = params["release_id"], params.get("page", 1)
        if not numeric_id(release_id):
            raise ProviderError("not_found", "无效的 Apple Music 专辑")
        api = (await self.connected()).api
        query = urlencode(dict(pagination(page), **{"include[songs]": "artists"}))
        album_data, result = await asyncio.gather(
            api.get_album(release_id),
            api.get_extended_api_data(f"/v1/catalog/{api.storefront}/albums/{release_id}/tracks?{query}"),
        )
        album = next((item for item in album_data.get("data") or [] if item["id"] == release_id), None)
        if not album:
            raise ProviderError("not_found", "Apple Music 未返回该专辑")
        rows = [dict(row, relationships=row["relationships"] | {"albums": {"data": [album]}})
                for row in resource_rows(result)]
        items = self.catalog_tracks(api, rows)
        return {"source": SOURCE, "release_id": release_id, "page": page, "items": items,
                "total": integer(album.get("attributes") or {}, "trackCount") or pagination(page)["offset"] + len(items),
                "next_page": page + 1 if result.get("next") else None}

    async def catalog_rows(self, api, path, optional=False, page_limit=None):
        """Traverse Apple's continuation as returned, retaining included performer data."""
        includes = [(key, value) for key, value in parse_qsl(urlsplit(path).query)
                    if key == "include" or key.startswith("include[")]
        pages = 0
        try:
            while path:
                payload = await api.get_extended_api_data(path)
                pages += 1
                for row in resource_rows(payload):
                    yield row
                if pages == page_limit:
                    return
                following = payload.get("next")
                if following and includes:
                    parts = urlsplit(following)
                    present = {key for key, _ in parse_qsl(parts.query)}
                    extra = urlencode([(key, value) for key, value in includes if key not in present])
                    if extra:
                        following = parts._replace(query="&".join(filter(None, (parts.query, extra)))).geturl()
                if following == path:
                    raise ProviderError("invalid_catalog", "Apple Music 重复返回同一个目录续页")
                path = following
        except Exception as error:
            if not optional or getattr(error, "status_code", None) != 404:
                raise

    async def artist_releases(self, api, artist_id):
        seen = set()
        for member in self.artist_aliases.group(api.storefront, artist_id)[1]:
            root = f"/v1/catalog/{api.storefront}/artists/{member}"
            for path, optional in ((f"{root}/albums?limit=25", False), (f"{root}/view/appears-on-albums?limit=25", True)):
                async for row in self.catalog_rows(api, path, optional):
                    key = row.get("id")
                    if row.get("type") == "albums" and numeric_id(key) and key not in seen:
                        seen.add(key)
                        yield row

    async def ordered_artist_releases(self, api, artist_id, sort):
        rows = self.artist_releases(api, artist_id)
        if sort == "default":
            async for row in rows:
                yield row
            return
        dated, undated = [], []
        async for row in rows:
            date = text(row.get("attributes") or {}, "releaseDate")
            (dated if date else undated).append(row)
        dated.sort(key=lambda row: text(row.get("attributes") or {}, "releaseDate"), reverse=sort == "release_new")
        for row in (*dated, *undated):
            yield row

    async def release_recordings(self, api, releases):
        root = f"/v1/catalog/{api.storefront}/albums"
        query = urlencode({"ids": ",".join(album["id"] for album in releases),
                           "include": "tracks", "include[songs]": "artists"})
        payload = await api.get_extended_api_data(f"{root}?{query}")
        expanded = {album["id"]: album for album in resource_rows(payload)}
        track_query = urlencode({"limit": PAGE_SIZE, "include[songs]": "artists"})
        for album in releases:
            key = album["id"]
            relation = (expanded.get(key, {}).get("relationships") or {}).get("tracks") or {}
            data = relation.get("data")
            if isinstance(data, list) and all(
                row.get("type") != "songs" or
                (row.get("attributes") and relationship(row, "artists")) for row in data
            ):
                for row in resource_rows({"data": data, "included": payload.get("included") or []}):
                    row["relationships"]["albums"] = {"data": [album]}
                    yield row
                continuation = relation.get("next")
            else:
                continuation = f"{root}/{key}/tracks?{track_query}"
            if continuation:
                async for row in self.catalog_rows(api, continuation, optional=True):
                    row["relationships"]["albums"] = {"data": [album]}
                    yield row

    async def artist_recordings(self, api, artist_id, sort="default"):
        root = f"/v1/catalog/{api.storefront}"
        query = urlencode({"limit": PAGE_SIZE, "include[songs]": "artists,albums"})
        _, members = self.artist_aliases.group(api.storefront, artist_id)
        popular = [f"{root}/artists/{member}/view/top-songs?{query}" for member in members]
        identities = set(members)
        seen = set()

        def credited(row):
            item = track(row)
            if item and identities.intersection(item["provider_data"]["artist_ids"]) and item["id"] not in seen:
                seen.add(item["id"])
                return self.artist_aliases.normalize_track(api.storefront, item)
            return None

        if sort == "hot":
            for path in popular:
                async for row in self.catalog_rows(api, path, optional=True):
                    if item := credited(row):
                        yield item
            return
        # The normal first page starts with Apple's popular songs.
        if sort == "default":
            async for row in self.catalog_rows(api, popular[0], optional=True, page_limit=2):
                if item := credited(row):
                    yield item
                if len(seen) > PAGE_SIZE:
                    break
        releases = self.ordered_artist_releases(api, artist_id, sort)
        while True:
            batch = []
            for _ in range(8):
                album = await anext(releases, None)
                if album is None:
                    break
                batch.append(album)
            if not batch:
                break
            async for song in self.release_recordings(api, batch):
                if item := credited(song):
                    if sort != "default":
                        album = relationship(song, "albums")[0]
                        item["provider_data"]["catalog_display"] = {"release_date": text(album.get("attributes") or {}, "releaseDate")}
                    yield item
        if sort == "default":
            for path in popular:
                async for row in self.catalog_rows(api, path, optional=True):
                    if item := credited(row):
                        yield item

    async def discography_page(self, api, artist_id, kind, page, refresh, sort="default"):
        canonical, members = self.artist_aliases.group(api.storefront, artist_id)
        key = (api.storefront, canonical, tuple(members), kind, sort)
        state = self.discographies.pop(key, None)
        if refresh or state is None or time.monotonic() - state["started"] >= 86400:
            iterator = self.ordered_artist_releases(api, artist_id, sort) if kind == "albums" else self.artist_recordings(api, artist_id, sort)
            state = {"items": [], "rows": iterator, "complete": False, "started": time.monotonic()}
        items = state["items"]
        # One look-ahead prevents an empty next page when a release just ended.
        start = (page - 1) * PAGE_SIZE
        end = start + PAGE_SIZE
        iterator = state["rows"]
        while not state["complete"] and len(items) <= end:
            row = await anext(iterator, None)
            if row is None:
                state["complete"] = True
                break
            items.append(album_card(row) if kind == "albums" else row)
        self.discographies[key] = state
        while len(self.discographies) > 8:
            self.discographies.popitem(last=False)
        return {"items": items[start:end], "next_page": page + 1 if len(items) > end else None,
                "total": len(items) if state["complete"] else None}

    async def artist_albums(self, params):
        artist_id, page = params["artist_id"], params.get("page", 1)
        sort = params.get("sort") or "default"
        anchor = await self.catalog_anchor(params["track"])
        result = {"source": SOURCE, "artist_id": artist_id, "page": page, "items": [], "total": 0, "next_page": None}
        if not anchor:
            return result | {"matched": False}
        api = (await self.connected()).api
        canonical, _ = self.artist_aliases.group(api.storefront, artist_id)
        if canonical not in anchor["provider_data"]["artist_ids"]:
            return result | {"matched": False}
        name = next((item["name"] for item in anchor["provider_data"]["artist_credits"] if item["id"] == canonical), None)
        await self.learn_artist_aliases(api, canonical, name)
        anchor = self.artist_aliases.normalize_track(api.storefront, anchor)
        canonical, members = self.artist_aliases.group(api.storefront, artist_id)
        if params.get("catalog_scope") == "discography" or len(members) > 1 or sort != "default":
            listing = await self.discography_page(api, canonical, "albums", page, params.get("refresh", False), sort)
            return result | {"matched": True, "anchor": anchor} | listing
        query = urlencode(pagination(page))
        albums = await api.get_extended_api_data(f"/v1/catalog/{api.storefront}/artists/{artist_id}/albums?{query}")
        items = [album_card(row) for row in albums.get("data") or [] if row.get("type") == "albums" and numeric_id(row.get("id"))]
        return result | {"matched": True, "anchor": anchor, "items": items,
                         "total": None if albums.get("next") else pagination(page)["offset"] + len(items),
                         "next_page": page + 1 if albums.get("next") else None}

    async def related_catalog(self, params):
        seed = params["track"]
        kind, page = params.get("kind", "album"), params.get("page", 1)
        requested_artist = params.get("artist_id")
        seed_data = seed.get("provider_data") or {}
        known_credit = (kind == "artist" and seed.get("source") == SOURCE and numeric_id(requested_artist)
                        and requested_artist in (seed_data.get("artist_ids") or [])
                        and any(credit.get("id") == requested_artist for credit in seed_data.get("artist_credits") or []))
        anchor = seed if known_credit else await self.catalog_anchor(seed)
        missing = {"source": SOURCE, "matched": False, "items": []}
        if not anchor:
            return missing
        data = anchor["provider_data"]
        result = {"source": SOURCE, "matched": True, "kind": kind, "page": page, "anchor": anchor,
                  "artists": data["artist_credits"], "items": [], "total": 0, "next_page": None, "page_size": PAGE_SIZE}
        if kind == "album":
            release_id = data.get("release_id")
            if not release_id:
                return missing
            album = await self.album_catalog({"release_id": release_id, "page": page})
            return result | album | {"collection": {"id": release_id, "name": anchor["album"]}}
        api = (await self.connected()).api
        artist_id, name = params.get("artist_id"), params.get("artist_name")
        canonical = self.artist_aliases.group(api.storefront, artist_id)[0] if artist_id else None
        artist = catalog_artist(data["artist_credits"], canonical, name)
        if not artist:
            return result if not artist_id and not name and len(data["artist_credits"]) > 1 else missing
        if not params.get("skip_profile"):
            await self.learn_artist_aliases(api, artist["id"], artist["name"])
        canonical, members = self.artist_aliases.group(api.storefront, artist["id"])
        sort = params.get("sort") or "default"
        if params.get("catalog_scope") == "discography" or len(members) > 1 or sort != "default":
            listing = await self.discography_page(api, canonical, "songs", page, params.get("refresh", False), sort)
            requested = artist_id or canonical
            anchor = self.artist_aliases.normalize_track(api.storefront, anchor)
            result["anchor"] = self.artist_request_track(anchor, requested, canonical)
            result["artists"] = [{**item, "id": requested} if item["id"] == canonical else item
                                 for item in anchor["provider_data"]["artist_credits"]]
            listing["items"] = [self.artist_request_track(item, requested, canonical) for item in listing["items"]]
            return result | {"collection": {**artist, "id": requested}} | listing
        query = urlencode(dict(pagination(page), **{"include[songs]": "artists,albums"}))
        songs = await api.get_extended_api_data(f"/v1/catalog/{api.storefront}/artists/{artist['id']}/view/top-songs?{query}")
        items = [item for item in self.catalog_tracks(api, resource_rows(songs)) if artist["id"] in item["provider_data"]["artist_ids"]]
        return result | {"collection": artist, "items": items, "total": None if songs.get("next") else pagination(page)["offset"] + len(items),
                         "next_page": page + 1 if songs.get("next") else None, "bounded": True}

    async def recommendations(self, params):
        page = params.get("page", 1)
        api = (await self.connected()).api
        sections = []
        query = urlencode(dict(pagination(page), types="songs,playlists"))
        chart_url = f"/v1/catalog/{api.storefront}/charts?{query}"
        if page == 1:
            charts, personal = await asyncio.gather(api.get_extended_api_data(chart_url),
                                                     api.get_extended_api_data("/v1/me/recommendations?limit=10"))
        else:
            charts = await api.get_extended_api_data(chart_url)
        results = charts.get("results") or {}
        song_charts = results.get("songs") or []
        playlist_charts = results.get("playlists") or []
        items = self.catalog_tracks(api, [row for chart in song_charts for row in chart.get("data") or []])
        hot = {"id": "charts", "title": "热门歌曲", "kind": "tracks", "items": items}
        totals = [(chart.get("meta") or {}).get("total") for chart in song_charts]
        if totals and all(type(total) is int and total >= 0 for total in totals):
            hot["track_count"] = sum(totals)
        elif page == 1 and song_charts and not any(chart.get("next") for chart in song_charts):
            hot["track_count"] = len(items)
        sections.append(hot)
        sections.append({"id": "editorial", "title": "精选歌单", "kind": "playlists",
                         "playlists": [playlist(row) for chart in playlist_charts for row in chart.get("data") or []
                                       if row.get("type") == "playlists"]})
        if page == 1:
            mixes = {row["id"]: playlist(row) for entry in resource_rows(personal)
                     for row in relationship(entry, "contents") if row.get("type") == "playlists"}
            sections.insert(0, {"id": "personal", "title": "为你推荐", "kind": "playlists",
                                "playlists": list(mixes.values())})
        return {"sections": sections, "items": items,
                "next_page": page + 1 if any(chart.get("next") for chart in song_charts + playlist_charts) else None}

    async def browse(self, params):
        page = params.get("page", 1)
        api = (await self.connected()).api
        query = urlencode(dict(pagination(page), types="songs", **{"include[songs]": "artists,albums"}))
        response = await api.get_extended_api_data(f"/v1/catalog/{api.storefront}/charts?{query}")
        charts = (response.get("results") or {}).get("songs") or []
        first = charts[0] if charts else {}
        rows = resource_rows({"data": first.get("data") or [], "included": response.get("included") or []})
        return {"items": self.catalog_tracks(api, rows), "next_page": page + 1 if first.get("next") else None}

    async def qualities(self, params):
        session = await self.connected()
        _, items, default = await session.audio_options(song_id(params["track_id"]))
        return {"items": items, "track_specific": True, "default_quality": default["id"] if default else None}

    async def playlists(self, params):
        page = params.get("page", 1)
        session = await self.connected()
        result = await session.api.get_library_playlists(
            limit=PAGE_SIZE, offset=(page - 1) * PAGE_SIZE,
        )
        items = []
        for row in result.get("data") or []:
            values = row.get("attributes") or {}
            kind = "created" if values.get("canEdit") is True else "collected"
            if params.get("collection", "all") not in ("all", kind):
                continue
            item = playlist(row)
            if not item["track_count_known"]:
                identifier = item["id"]
                key = (identifier, values.get("lastModifiedDate"))
                cached = self.playlist_counts.get(key)
                if cached and cached[1] is not None:
                    item.update(track_count=cached[1], track_count_known=True)
                if (not cached or cached[0] <= time.monotonic()) and key not in self.count_jobs and len(self.count_jobs) < 30:
                    self.count_jobs[key] = asyncio.create_task(self.count_playlist(session.api, key))
            items.append(item)
        return {"items": items, "next_page": page + 1 if result.get("next") else None}

    async def count_playlist(self, api, key):
        identifier, _ = key
        count = None
        try:
            if not re.fullmatch(r"[A-Za-z0-9._-]{1,128}", identifier):
                return
            async with self.count_limit:
                url = f"/v1/me/library/playlists/{identifier}/tracks?limit={PAGE_SIZE}&offset=0"
                size = 0
                visited = set()
                while url and url not in visited and len(visited) < 400:
                    visited.add(url)
                    result = await api.get_extended_api_data(url)
                    total = (result.get("meta") or {}).get("total")
                    if type(total) is int and total >= 0:
                        count = total
                        break
                    size += len(result.get("data") or [])
                    url = result.get("next")
                    if not url:
                        count = size
                        break
        except Exception:
            previous = self.playlist_counts.get(key)
            count = previous[1] if previous else None
        finally:
            self.playlist_counts[key] = (time.monotonic() + (300 if count is not None else 25), count)
            self.playlist_counts.move_to_end(key)
            if len(self.playlist_counts) > 128:
                self.playlist_counts.popitem(last=False)
            self.count_jobs.pop(key, None)

    async def playlist_tracks(self, params):
        identifier = params["playlist_id"]
        if not re.fullmatch(r"[A-Za-z0-9._-]{1,128}", identifier):
            raise ProviderError("not_found", "无效的 Apple Music 歌单")
        page = params.get("page", 1)
        api = (await self.connected()).api
        if identifier.startswith("pl."):
            path, include = f"/v1/catalog/{api.storefront}/playlists", {"include[songs]": "artists,albums"}
        else:
            path, include = "/v1/me/library/playlists", {"include[library-songs]": "catalog"}
        query = urlencode(pagination(page) | include)
        result = await api.get_extended_api_data(f"{path}/{identifier}/tracks?{query}")
        items = self.catalog_tracks(api, resource_rows(result))
        next_page = page + 1 if result.get("next") else None
        # The offset counts provider rows, some of which may have no playable catalog ID.
        # Only a complete first page gives an exact count of playable tracks.
        return {"items": items, "total": pagination(page)["offset"] + len(items), "playlist_id": identifier,
                "total_known": page == 1 and next_page is None, "next_page": next_page}

    async def playlist_snapshot(self, params):
        identifier = params["playlist_id"]
        if not re.fullmatch(r"p\.[A-Za-z0-9._-]{1,126}", identifier):
            raise ProviderError("not_found", "只能同步 Apple Music 个人资料库中的歌单")
        api = (await self.connected()).api
        library = await api.get_library_playlist(identifier, include="catalog", limit=1)
        item = next((row for row in library.get("data") or [] if row["id"] == identifier), None)
        if not item:
            raise ProviderError("not_found", "资料库里没有这份 Apple Music 歌单")
        info = playlist(item)
        pages = []
        for page in range(1, 401):
            result = await self.playlist_tracks({"playlist_id": identifier, "page": page})
            pages.extend(result["items"])
            if result["next_page"] is None:
                ids = [item["id"] for item in pages]
                revision = hashlib.sha256(json.dumps([info["name"], ids], separators=(",", ":")).encode()).hexdigest()
                return {"playlist_id": identifier, "name": info["name"], "track_ids": ids,
                        "items": pages, "revision": revision, "writable": info["writable"]}
        raise ProviderError("playlist_too_large", "同步歌单最多一万条，请缩小歌单后重试")

    async def playlist_apply(self, params):
        ids = params.get("track_ids")
        if params.get("action") != "add" or not isinstance(ids, list) or not 1 <= len(ids) <= 100:
            raise ProviderError("playlist_read_only", "此接口仅支持每次追加 1–100 首曲目")
        for identifier in ids:
            song_id(identifier)
        session = await self.connected()
        if params.get("account_context") != session.context:
            raise ProviderError("account_changed", "音源账号已切换，未修改歌单")
        before = await self.playlist_snapshot(params)
        if not before["writable"]:
            raise ProviderError("playlist_read_only", "只能追加到当前账号可编辑的 Apple Music 歌单")
        saved = set(before["track_ids"])
        missing = list(dict.fromkeys(item for item in ids if item not in saved))
        if not missing:
            return before
        if params.get("revision") != before["revision"]:
            raise ProviderError("playlist_conflict", "云端歌单已变化，请先刷新")
        await session.append_playlist(params["playlist_id"], [song_id(item) for item in missing])
        for delay in (0.2, 0.8, 2.0):
            await asyncio.sleep(delay)
            after = await self.playlist_snapshot(params)
            if set(missing) <= set(after["track_ids"]):
                return after
        raise ProviderError("playlist_update_pending", "Apple Music 已接收追加请求，等待云端歌单刷新")

    async def lyrics(self, params):
        return await (await self.connected()).lyrics(song_id(params["track_id"]))

    async def resolve(self, params):
        identifier = song_id(params["track_id"])
        quality = params.get("quality") or QUALITIES[0]["id"]
        quality = QUALITY_ALIASES.get(quality, quality)
        if quality not in QUALITY_IDS:
            raise ProviderError("quality_unavailable", "Apple Music 插件未声明该音质设置")
        session = await self.connected()
        hint = (params.get("provider_data") or {}).get("quality_hint") or {}
        catalog_quality = hint.get("label") if isinstance(hint, dict) else None
        original = None
        playback = None
        if params.get("purpose") == "playback":
            playback, audio = await session.playback(identifier, quality, catalog_quality)
        if playback is None:
            original = await session.rendition(identifier, quality, catalog_quality)
            audio = original.audio
            options = MANIFEST["original_download_concurrency"]
            limit = params.get("download_concurrency", options["default"])
            session.download_slots.configure(limit if type(limit) is int and 1 <= limit <= options["max"] else options["default"])
        if self.media is None:
            shutil.rmtree(self.staging, ignore_errors=True)
            self.media = MediaStage(self.staging, session.download, session.download_slots)
        actual = audio["quality"]
        memory = params.get("memory_staging_directory") if original is not None else None
        memory = Path(memory) if isinstance(memory, str) else None
        url, asset = self.media.issue((identifier, actual), playback, original=original,
                                      memory=memory)
        result = {"url": url, "format": "aac" if actual in AAC_QUALITIES else "alac", "quality": actual, "recording_id": params["track_id"],
                  "expires_in": EXPIRES, "verified": False, "cache_allowed": playback is None, "download_allowed": False}
        if actual in ALAC_TIERS and audio.get("song_id") == identifier:
            result["loudness_header"] = True
        if original is not None:
            result["original_priority"] = True
        if memory is not None:
            result["memory_staging_bytes"] = await original.staging_bytes() or 0
        result["quality_label"] = ALAC_TIERS.get(actual, "AAC · 有损回退")
        if playback is not None:
            result["expected_size"] = playback.size
        result.update({key: audio[key] for key in ("sample_rate", "bit_depth") if key in audio})
        if asset:
            result.update(asset.audio, expected_size=asset.size)
        return result


METHODS = {"health", "login_start", "login_poll", "login_challenge", "logout", "search", "browse", "track_lookup", "playlists", "playlist_tracks",
           "lyrics", "resolve", "qualities", "recommendations", "metadata", "related_catalog", "artist_albums", "album_catalog", "artist_profile",
           "playlist_snapshot", "playlist_apply"}


def error_response(error: Exception) -> dict:
    if isinstance(error, ProviderError):
        return {"code": error.code, "message": str(error)}
    if isinstance(error, TimeoutError):
        return {"code": "provider_timeout", "message": "Apple Music 或 Wrapper 响应超时"}
    if getattr(error, "status_code", None) == 429:
        return {"code": "provider_rate_limit", "message": "Apple Music 暂时限流，请稍后重试"}
    if getattr(error, "service", None) and temporary_failure(error):
        service = "Wrapper" if getattr(error, "service", None) == "wrapper" else "Apple Music"
        return {"code": "provider_temporarily_unavailable", "message": f"{service} 繁忙或暂时不可达，自动重试后仍未恢复"}
    if type(error).__name__ == "GamdlAuthenticationError" or getattr(error, "status_code", None) in (401, 403):
        return {"code": "authentication_required", "message": "请检查 Wrapper 登录状态和订阅"}
    if type(error).__name__ == "GamdlApiResponseError" and str(error).startswith("Unsupported Wrapper v2"):
        return {"code": "wrapper_incompatible", "message": "需要使用兼容的 Wrapper v2 1.x 版本"}
    # Upstream exception details can include credentials, paths, or signed media URLs.
    return {"code": "provider_error", "message": "Apple Music 或 Wrapper 未能完成请求，请检查连接及版本"}


async def main():
    connector = Connector(Path(os.environ["RMUSIC_PROVIDER_DATA_DIR"]))
    try:
        while line := await asyncio.to_thread(sys.stdin.readline):
            request = json.loads(line)
            response = {"id": request["id"]}
            try:
                method = request["method"]
                if method == "manifest":
                    response["result"] = MANIFEST
                elif method == "contract":
                    response["result"] = {"version": 1, "methods": sorted(METHODS)}
                elif method in METHODS:
                    params = request.get("params") or {}
                    connector.artist_aliases.refresh()
                    full_catalog = method in {"related_catalog", "artist_albums"} and params.get("catalog_scope") == "discography"
                    response["result"] = await asyncio.wait_for(
                        getattr(connector, method)(params),
                        300 if method in {"playlist_snapshot", "playlist_apply"}
                        else 47 if method in {"login_start", "login_challenge"}
                        else 46 if method in {"resolve", "health"} else 42 if full_catalog else 12,
                    )
                else:
                    raise ProviderError("method_not_found", "音源未声明此操作")
            except Exception as error:
                response["error"] = error_response(error)
                if request.get("method") != "login_start" and response["error"]["code"] == "authentication_required":
                    await connector.close()
            print(json.dumps(response, ensure_ascii=False, allow_nan=False), flush=True)
    finally:
        await connector.close()


if __name__ == "__main__":
    asyncio.run(main())
