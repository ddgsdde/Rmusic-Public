"""OpenSubsonic v1.16.1 connector. All upstream requests and credentials stay here."""
from __future__ import annotations

import datetime
import hashlib
import json
import math
import os
from pathlib import Path
import re
import secrets
import sys
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode, urlsplit
from urllib.request import HTTPRedirectHandler, build_opener
from uuid import UUID

MANIFEST = json.loads(Path(__file__).with_name("manifest.json").read_text(encoding="utf-8"))
SOURCE = MANIFEST["id"]
PAGE_SIZE = 30
LOSSLESS = {"flac", "alac", "wav", "aiff", "ape", "wv", "dsf", "dff", "tta"}
MAX_RESPONSE = 16 * 1024 * 1024


class ProviderError(Exception):
    def __init__(self, code, message):
        super().__init__(message)
        self.code = code


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


HTTP = build_opener(NoRedirect())


def number(value, default=0):
    try:
        result = float(value)
        return result if math.isfinite(result) else default
    except (ValueError, TypeError):
        return default


def display(row, key):
    value = row.get(key)
    return value if isinstance(value, str) else ""


def artist_credits(row, key="artists"):
    credits = [{"id": str(item["id"]), "name": item["name"]}
               for item in row.get(key) or [] if item.get("id") and item.get("name")]
    if key == "artists" and not credits and row.get("artistId") and row.get("artist"):
        credits = [{"id": str(row["artistId"]), "name": row["artist"]}]
    return credits


def identifiers(row, release):
    result = {}
    value = row.get("isrc") or []
    for raw in value if isinstance(value, list) else [value]:
        isrc = re.sub(r"[\s-]", "", str(raw)).upper()
        if re.fullmatch(r"[A-Z]{2}[A-Z0-9]{3}[0-9]{7}", isrc):
            result["isrc"] = isrc
            break
    barcode = row.get("barcode") or release.get("barcode") or release.get("upc")
    if barcode and re.fullmatch(r"\d{8,14}", str(barcode)):
        result["barcode"] = str(barcode)
    external = {}
    for key, raw in (
        ("recording", row.get("musicBrainzId")),
        ("release", release.get("musicBrainzId") or row.get("musicBrainzReleaseId")),
        ("release_group", release.get("musicBrainzReleaseGroupId")),
        ("artist", row.get("musicBrainzArtistId")),
    ):
        if raw:
            try:
                external[key] = [str(UUID(str(raw)))]
            except ValueError:
                pass
    if external:
        result["musicbrainz"] = external
    return result


def replay_gain(row):
    gain = row.get("replayGain") or {}
    reference = -18.0
    track_gain = number(gain.get("trackGain"), float("nan"))
    peak = number(gain.get("trackPeak"))
    if not (-40 <= track_gain <= 30 and 0 < peak <= 2):
        return None
    return {"gain_db": track_gain, "sample_peak": peak, "reference_lufs": reference}


def paged(items, page):
    start = (page - 1) * PAGE_SIZE
    return items[start:start + PAGE_SIZE], (page + 1 if start + PAGE_SIZE < len(items) else None)


class Connector:
    def __init__(self, state_file):
        self.state_file = state_file
        self.credentials = self.load_credentials()
        self.auth_expired = False
        self.album_data = {}

    def load_credentials(self):
        try:
            return json.loads(self.state_file.read_text(encoding="utf-8"))
        except FileNotFoundError:
            return None

    def account(self, credentials):
        return hashlib.sha256(
            (credentials["address"] + "\0" + credentials["username"]).encode()
        ).hexdigest()

    def server(self):
        if not self.credentials:
            raise ProviderError("authentication_required", "请先连接音乐服务器")
        return hashlib.sha256(self.credentials["address"].encode()).hexdigest()[:16]

    def url(self, endpoint, args=None, credentials=None):
        credentials = credentials or self.credentials
        if not credentials:
            raise ProviderError("authentication_required", "请先连接音乐服务器")
        salt = secrets.token_hex(12)
        token = hashlib.md5((credentials["password"] + salt).encode(), usedforsecurity=False).hexdigest()
        query = {"u":credentials["username"], "t":token, "s":salt, "v":"1.16.1", "c":"R-Music", "f":"json"}
        query.update(args or {})
        return f'{credentials["address"]}/rest/{endpoint}.view?{urlencode(query, doseq=True)}'

    def call(self, endpoint, args=None, credentials=None, optional=False):
        try:
            with HTTP.open(self.url(endpoint, args, credentials), timeout=10) as response:
                data = response.read(MAX_RESPONSE + 1)
            if len(data) > MAX_RESPONSE:
                raise ProviderError("response_too_large", "音乐服务器响应过大")
            result = json.loads(data)["subsonic-response"]
        except HTTPError as error:
            if optional and error.code in (404, 501):
                return {}
            if error.code in (401, 403):
                raise ProviderError("authentication_failed", "音乐服务器拒绝了账号或访问权限") from None
            raise ProviderError("upstream_failed", "音乐服务器返回 HTTP 错误") from None
        except (URLError, OSError, ValueError, KeyError):
            raise ProviderError("upstream_failed", "无法读取音乐服务器响应") from None
        if result.get("status") == "ok":
            return result
        code = result.get("error", {}).get("code")
        if optional and code in (0, 10, 70):
            return {}
        if code in (40, 41, 50):
            raise ProviderError("authentication_failed", "音乐服务器拒绝了账号或访问权限")
        if code == 70:
            raise ProviderError("not_found", "音乐服务器未找到该项目")
        raise ProviderError("upstream_failed", "音乐服务器未能完成请求")

    def login_start(self, params):
        values = params.get("credentials") or {}
        address = values.get("address", "").strip().rstrip("/")
        parsed = urlsplit(address)
        username, password = values.get("username", "").strip(), values.get("password", "")
        if (parsed.scheme not in ("http", "https") or not parsed.hostname or parsed.username
                or parsed.password or parsed.query or parsed.fragment or not username or not password):
            raise ProviderError("invalid_credentials", "请填写有效的 HTTP(S) 服务器地址和账号")
        credentials = dict(address=address, username=username, password=password)
        self.call("ping", credentials=credentials)
        self.state_file.parent.mkdir(parents=True, exist_ok=True)
        staging = self.state_file.with_suffix(".new")
        with os.fdopen(os.open(staging, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w", encoding="utf-8") as stream:
            json.dump(credentials, stream)
        os.replace(staging, self.state_file)
        self.credentials = credentials
        self.auth_expired = False
        self.album_data.clear()
        return {"status":"authenticated", "login_type":"server"}

    def health(self, params=None):
        if self.credentials and params and params.get("verify_authentication"):
            try:
                self.call("ping")
                self.auth_expired = False
            except ProviderError as error:
                if error.code != "authentication_failed":
                    raise
                self.auth_expired = True
        return {"status":"ready", "authenticated":bool(self.credentials) and not self.auth_expired,
                **({"auth_status":"expired"} if self.auth_expired else {}),
                "account_context":self.account(self.credentials) if self.credentials else "anonymous"}

    def logout(self):
        self.state_file.unlink(missing_ok=True)
        self.credentials = None
        self.auth_expired = False
        self.album_data.clear()
        return self.health()

    def song_id(self, id):
        prefix = f"{SOURCE}:{self.server()}:"
        if not isinstance(id, str) or not id.startswith(prefix) or not id[len(prefix):]:
            raise ProviderError("not_found", "曲目不属于当前音乐服务器")
        return id[len(prefix):]

    def album(self, album_id):
        if album_id:
            return self.call("getAlbum", {"id":album_id})["album"]
        return {}

    def track(self, row, release=None):
        key = f"{SOURCE}:{self.server()}:{row['id']}"
        release = release or self.album_data.get(str(row.get("albumId") or ""), {})
        credits = artist_credits(row)
        album_id = row.get("albumId") or release.get("id")
        album_credits = artist_credits(row, "albumArtists") or artist_credits(release)
        fmt = display(row, "suffix").lower() or "unknown"
        if fmt == "m4a" and display(row, "contentType") == "audio/alac":
            fmt = "alac"
        year = int(number(row.get("year") or release.get("year")))
        date = row.get("originalReleaseDate") or release.get("originalReleaseDate") or {}
        if isinstance(date, dict) and date.get("year"):
            value = str(date["year"])
            if date.get("month"):
                value += f"-{int(date['month']):02}"
                if date.get("day"):
                    value += f"-{int(date['day']):02}"
        else:
            value = str(year) if year else ""
        data = {
            "release_id":str(album_id) if album_id else None,
            "release_date":value,
            "artist_ids":[credit["id"] for credit in credits],
            "artist_credits":credits,
            "genre":display(row, "genre"),
            "identifiers":identifiers(row, release),
            "quality_hint":{"quality":"original", "label":"源文件", "verified":False},
        }
        gain = replay_gain(row)
        if gain:
            data["provider_replay_gain"] = gain
        try:
            created = int(datetime.datetime.fromisoformat(row.get("created", "").replace("Z","+00:00")).timestamp())
        except (ValueError, AttributeError):
            created = 0
        return {
            "id":key, "source":SOURCE, "recording_id":key, "available":True,
            "title":display(row,"title"), "artist":" / ".join(credit["name"] for credit in credits) or display(row,"artist"),
            "album":display(row,"album"), "album_artist":" / ".join(credit["name"] for credit in album_credits) or display(release,"artist") or display(row,"artist"),
            "duration":max(0, number(row.get("duration"))), "disc_number":int(number(row.get("discNumber"))),
            "track_number":int(number(row.get("track"))), "format":fmt,
            "sample_rate":int(number(row.get("samplingRate"))), "bit_depth":int(number(row.get("bitDepth"))),
            "channels":int(number(row.get("channelCount"))), "bitrate":int(number(row.get("bitRate"))) * 1000,
            "cover_url":None, "created_at":created, "provider_data":data,
        }

    def get_song(self, id):
        row = self.call("getSong", {"id":self.song_id(id)})["song"]
        if str(row["id"]) != self.song_id(id):
            raise ProviderError("not_found", "音乐服务器返回了其他歌曲")
        return row

    def track_lookup(self, params):
        row = self.get_song(params["track_id"])
        return {"track":self.track(row, self.album(row.get("albumId")))}

    def search(self, params):
        query = (params.get("query") or params.get("q") or "").strip()
        count = min(50, max(1, int(params.get("limit", PAGE_SIZE))))
        result = self.call("search3", {"query":query, "artistCount":0, "albumCount":10, "songCount":count})["searchResult3"]
        for album in result.get("album") or []:
            self.album_data[str(album["id"])] = album
        if len(self.album_data) > 128:
            self.album_data = dict(list(self.album_data.items())[-128:])
        tracks = [self.track(row) for row in result.get("song") or []]
        return {"items":tracks, "total":len(tracks)}

    def qualities(self, params):
        track = self.track(self.get_song(params["track_id"]))
        return {"items":[item for item in MANIFEST["quality_options"]
                         if item["id"] == "original" or track["format"] in LOSSLESS]}

    def resolve(self, params):
        row = self.get_song(params["track_id"])
        track = self.track(row)
        quality = params.get("quality") or "original"
        if quality not in ("original","lossless_only") or quality == "lossless_only" and track["format"] not in LOSSLESS:
            raise ProviderError("quality_unavailable", "服务器没有提供此曲目的所选原始音质")
        user = self.call("getUser", {"username":self.credentials["username"]}, optional=True).get("user") or {}
        download = user.get("downloadRole") is True
        endpoint = "download" if download else "stream"
        options = {"id":row["id"]}
        if not download:
            options["format"] = "raw"
        result = {
            "url":self.url(endpoint, options), "quality":quality, "format":track["format"],
            "duration":track["duration"], "sample_rate":track["sample_rate"], "channels":track["channels"],
            "bit_depth":track["bit_depth"], "expected_size":int(number(row.get("size"))),
            "recording_id":track["recording_id"], "expires_in":120,
            "cache_allowed":download, "download_allowed":download, "verified":False,
        }
        if result["expected_size"] <= 0:
            del result["expected_size"]
        if gain := track["provider_data"].get("provider_replay_gain"):
            result["provider_replay_gain"] = gain
        return result

    def match(self, seed):
        if seed.get("source") == SOURCE:
            return self.get_song(seed["id"])
        isrc = (seed.get("provider_data", {}).get("identifiers") or {}).get("isrc")
        name = seed.get("title","").strip()
        if not name:
            return None
        rows = self.call("search3", {"query":name, "artistCount":0, "albumCount":0, "songCount":40})["searchResult3"].get("song") or []
        def canonical(text):
            return "".join(text.casefold().split())
        matches = []
        for row in rows:
            track = self.track(row)
            same_edition = all(canonical(track[key]) == canonical(seed.get(key,"")) and track[key]
                               for key in ("title","artist","album"))
            if not same_edition or abs(track["duration"] - number(seed.get("duration"))) > 2:
                continue
            if isrc and track["provider_data"]["identifiers"].get("isrc") not in (None, isrc):
                continue
            if any(seed.get(key) and track[key] and seed[key] != track[key] for key in ("track_number","disc_number")):
                continue
            matches.append(row)
        return matches[0] if len(matches) == 1 else None

    def metadata(self, params):
        row = self.match(params.get("track") or {})
        if not row:
            return {"matched":False,"source":SOURCE}
        release = self.album(row.get("albumId"))
        track = self.track(row, release)
        return {"matched":True, "source":SOURCE, "track":track, "artists":track["provider_data"]["artist_credits"],
                "background":{"release_date":track["provider_data"]["release_date"]}}

    def playlist_items(self):
        items = self.call("getPlaylists").get("playlists", {}).get("playlist") or []
        return [{"id":str(row["id"]), "name":display(row,"name"), "source":SOURCE, "kind":"created",
                 "track_count":int(number(row.get("songCount"))), "cover_url":None} for row in items]

    def playlists(self, params):
        items = [] if params.get("collection") == "collected" else self.playlist_items()
        items, next_page = paged(items, int(params.get("page",1)))
        return {"items":items,"next_page":next_page}

    def playlist_tracks(self, params):
        id = str(params["playlist_id"])
        result = self.call("getPlaylist", {"id":id})["playlist"]
        rows = result.get("entry") or []
        selected, next_page = paged(rows, int(params.get("page",1)))
        return {"playlist_id":id,"items":[self.track(row) for row in selected],
                "total":len(rows),"next_page":next_page}

    def sync(self, params):
        if params.get("playlist_id"):
            return self.playlist_tracks(params)
        page = self.playlists(params)
        return {"items":[],"playlists":page["items"],"next_page":page["next_page"]}

    def recommendations(self, params):
        page = int(params.get("page",1))
        count = min(30, max(1, int(params.get("limit") or 20)))
        seed = params.get("seed_track_id")
        rows = []
        if seed and seed.startswith(f"{SOURCE}:{self.server()}:"):
            rows = self.call("getSimilarSongs2", {"id":self.song_id(seed),"count":count},optional=True).get("similarSongs2",{}).get("song") or []
        if not rows and page == 1:
            rows = self.call("getRandomSongs", {"size":count}).get("randomSongs",{}).get("song") or []
        results = [self.track(row) for row in rows[:count]]
        return {"items":results,"next_page":None,
                "sections":[{"id":"rotation","title":"服务器选曲","kind":"tracks","items":results}]}

    def related_catalog(self, params):
        row = self.match(params["track"])
        kind, page = params.get("kind","album"), int(params.get("page",1))
        if not row:
            return {"matched":False,"source":SOURCE,"items":[]}
        release = self.album(row.get("albumId"))
        anchor = self.track(row, release)
        artists = anchor["provider_data"]["artist_credits"]
        result = {"source":SOURCE,"matched":True,"kind":kind,"page":page,"anchor":anchor,
                  "artists":artists,"items":[],"total":0,"next_page":None,"page_size":PAGE_SIZE}
        if kind == "album":
            if not release:
                return {"matched":False,"source":SOURCE,"items":[]}
            entity, title = str(release["id"]), anchor["album"]
            rows = [self.track(item, release) for item in (release.get("song") or [])]
        else:
            selected = params.get("artist_id")
            candidates = [artist for artist in artists if not params.get("artist_name") or artist["name"] == params["artist_name"]]
            artist = next((artist for artist in artists if artist["id"] == selected), None) if selected else (
                candidates[0] if len(candidates) == 1 else None)
            if not artist:
                return result if len(artists) > 1 and not selected else {"matched":False,"source":SOURCE,"items":[]}
            entity, title = artist["id"], artist["name"]
            offset = (page - 1) * PAGE_SIZE
            # Retain exact performer matches from the server's paged search.
            search = self.call("search3", {"query":title, "artistCount":0, "albumCount":0,
                                            "songCount":PAGE_SIZE, "songOffset":offset})["searchResult3"]
            upstream = search.get("song") or []
            rows = [self.track(item) for item in upstream[:PAGE_SIZE]]
            rows = [item for item in rows if entity in item["provider_data"]["artist_ids"]]
            if not upstream and page == 1 and release:
                rows = [self.track(item, release) for item in release.get("song") or [] if any(
                    credit["id"] == entity for credit in artist_credits(item))]
            next_page = page + 1 if len(upstream) == PAGE_SIZE else None
            return result | {"collection":{"id":entity,"name":title},"items":rows[:PAGE_SIZE],
                             "total":offset + len(rows),"next_page":next_page,"bounded":True}
        selected_rows, next_page = paged(rows,page)
        return result | {"collection":{"id":entity,"name":title},"items":selected_rows,
                         "total":len(rows),"next_page":next_page}

    def artist_profile(self, params):
        identity = params.get("artist_id")
        if not identity:
            row = self.match(params["track"])
            matches = {artist["id"] for artist in artist_credits(row or {})
                       if artist["name"] == params.get("artist_name")}
            if len(matches) == 1:
                identity = matches.pop()
        if not identity:
            return {"source": SOURCE, "matched": False}
        info = self.call("getArtistInfo2", {"id": identity}, optional=True).get("artistInfo2") or {}
        return {"source": SOURCE, "matched": True, "id": identity,
                "description": info.get("biography"), "image_url": info.get("largeImageUrl") or info.get("mediumImageUrl")}

    def artist_albums(self, params):
        row = self.match(params["track"])
        artist = params["artist_id"]
        page = int(params.get("page",1))
        if not row or artist not in [item["id"] for item in artist_credits(row)]:
            return {"matched":False,"source":SOURCE,"artist_id":artist,"page":page,"items":[],"total":0,"next_page":None}
        albums = self.call("getArtist", {"id":artist})["artist"].get("album") or []
        rows, next_page = paged(albums,page)
        return {"matched":True,"source":SOURCE,"anchor":self.track(row),"artist_id":artist,"page":page,
                "items":[{"source":SOURCE,"release_id":str(item["id"]),"title":item.get("name") or item.get("title"),
                          "track_count":item.get("songCount"),"release_date":str(item.get("year") or "")} for item in rows],
                "total":len(albums),"next_page":next_page}

    def album_catalog(self, params):
        id, page = str(params["release_id"]), int(params.get("page",1))
        album = self.album(id)
        rows = album.get("song") or []
        selected, next_page = paged(rows,page)
        return {"source":SOURCE,"release_id":str(album["id"]),"page":page,"total":len(rows),
                "items":[self.track(row,album) for row in selected],"next_page":next_page}

    def lyrics(self, params):
        id = self.song_id(params["track_id"])
        response = self.call("getLyricsBySongId", {"id":id},optional=True)
        lists = response.get("lyricsList",{}).get("structuredLyrics") or []
        best = next((row for row in lists if row.get("synced")), lists[0] if lists else {})
        def clean(text):
            return "\n".join(line for line in text.splitlines()
                             if not re.match(r"\s*<[/!?A-Za-z][^>]*>", line))
        if not best:
            song = self.get_song(params["track_id"])
            text = self.call("getLyrics", {"artist":song.get("artist",""),"title":song.get("title","")},optional=True).get("lyrics",{}).get("value","")
            text = clean(text)
            return {"format":"lrc" if re.search(r"\[\d+:\d+",text) else "plain","text":text,"source":SOURCE,"offset_ms":0}
        def line(row):
            text = clean(row.get("value",""))
            if not best.get("synced") or row.get("start") is None:
                return text
            seconds = max(0, number(row["start"]))/1000
            return f"[{int(seconds//60):02}:{seconds%60:06.3f}]{text}"
        text = "\n".join(line(row) for row in best.get("line") or [])
        return {"format":"lrc" if best.get("synced") else "plain","text":text,"source":SOURCE,
                "offset_ms":int(number(best.get("offset")))}


METHODS = {
    "health","login_start","logout","search","resolve","qualities","track_lookup","metadata","playlists",
    "playlist_tracks","sync","recommendations","related_catalog","artist_albums","album_catalog","artist_profile","lyrics",
}


def main():
    connector = Connector(Path(os.environ["RMUSIC_PROVIDER_DATA_DIR"]) / "account.json")
    for line in sys.stdin:
        message = json.loads(line)
        response = {"id":message["id"]}
        try:
            method, params = message["method"], message.get("params") or {}
            if method == "manifest":
                result = MANIFEST
            elif method == "contract":
                result = {"version":1,"methods":sorted(METHODS)}
            elif method in METHODS:
                handler = getattr(connector, method)
                result = handler() if method == "logout" else handler(params)
            else:
                raise ProviderError("method_not_found", "音源未实现此操作")
            response["result"] = result
        except ProviderError as error:
            response["error"] = {"code":error.code,"message":str(error)}
        except (ValueError, TypeError, KeyError, OSError):
            response["error"] = {"code":"provider_error","message":"音乐服务器返回的数据无效"}
        print(json.dumps(response, ensure_ascii=False, allow_nan=False),flush=True)


if __name__ == "__main__":
    main()
