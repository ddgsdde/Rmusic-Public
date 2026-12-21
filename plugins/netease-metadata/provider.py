"""Unauthenticated Chinese artist profiles from NetEase Cloud Music."""
import json
from pathlib import Path
import sys
from urllib.parse import urlencode, urlsplit
from urllib.request import Request, urlopen

MANIFEST = json.loads(Path(__file__).with_name("manifest.json").read_text(encoding="utf-8"))
SOURCE = MANIFEST["id"]
BASE = "https://music.163.com"


def request(path, query=None, form=None):
    url = BASE + path + ("?" + urlencode(query) if query else "")
    body = urlencode(form).encode() if form else None
    headers = {"User-Agent": "Mozilla/5.0", "Referer": BASE + "/"}
    with urlopen(Request(url, data=body, headers=headers), timeout=8) as response:
        data = json.loads(response.read(2 * 1024 * 1024))
    if data.get("code") != 200:
        raise ValueError("NetEase response unavailable")
    return data


def normalized(value):
    return "".join((value or "").casefold().split())


def search_recordings(track, credit):
    if not credit or not track.get("title") or not track.get("album") or not track.get("duration", 0) > 0:
        return []
    hits = request("/api/search/get/web", form={
        "s": f"{track['title']} {credit}", "type": 1, "limit": 30, "offset": 0,
    }).get("result") or {}
    return hits.get("songs") or []


def same_edition(song, track):
    return (normalized(song.get("name")) == normalized(track["title"])
            and normalized((song.get("album") or {}).get("name")) == normalized(track["album"])
            and abs((song.get("duration") or 0) / 1000 - track["duration"]) <= 2)


def same_lyric_edition(song, track):
    if same_edition(song, track):
        return True
    # Apple adds " - Single" to a self-titled single. Keep all other
    # edition markers (Live, Remix, EP, etc.) and the full credit check.
    album = (track.get("album") or "").strip()
    suffix = " - Single"
    return (album.endswith(suffix)
            and normalized(album[:-len(suffix)]) == normalized(track["title"])
            and same_edition(song, track | {"album": album[:-len(suffix)]}))


def artist_aliases(artist):
    return {normalized(name) for name in [artist.get("name"), *(artist.get("alias") or [])] if name}


def lyric_lookup(params):
    track = params.get("track") or {}
    named = (track.get("provider_data") or {}).get("artist_credits") or []
    credits = [person["name"] for person in named if person.get("name")] or [track.get("artist")]
    empty = {"format": "plain", "text": "", "source": SOURCE, "offset_ms": 0}
    selected = params.get("recording")
    if selected:
        if not selected.isascii() or not selected.isdecimal():
            raise ValueError("Invalid recording")
        basis = "manual"
    else:
        matches = {}
        for song in search_recordings(track, credits[0]):
            people = song.get("artists") or []
            names = {normalized(credit) for credit in credits}
            assignments = [artist_aliases(person) & names for person in people]
            if (song.get("id") and same_lyric_edition(song, track) and len(people) == len(names)
                    and all(len(assignment) == 1 for assignment in assignments)
                    and set().union(*assignments) == names):
                matches[str(song["id"])] = song
        if len(matches) != 1:
            choices = [{"id": identity, "title": song.get("name"),
                        "artist": " / ".join(person.get("name") or "" for person in song["artists"]),
                        "album": (song.get("album") or {}).get("name", ""),
                        "duration": (song.get("duration") or 0) / 1000}
                       for identity, song in list(matches.items())[:8]]
            return empty | {"match": {"status": "ambiguous", "candidates": choices} if choices else {"status": "not_found"}}
        selected = next(iter(matches))
        basis = "recording_tags"
    result = request("/api/song/lyric", {"id": selected, "lv": -1, "tv": -1, "rv": -1})
    text = lambda key: ((result.get(key) or {}).get("lyric") or "").strip()
    return empty | {"format": "lrc", "text": text("lrc"), "translation": text("tlyric"), "romanization": text("romalrc"),
                    "match": {"status": "matched", "recording": selected, "basis": basis}}


def find_artist(songs, track, artist_name):
    matches = set()
    for song in songs:
        if not same_edition(song, track):
            continue
        for artist in song.get("artists") or []:
            if normalized(artist_name) in artist_aliases(artist) and artist.get("id"):
                matches.add(str(artist["id"]))
    return next(iter(matches)) if len(matches) == 1 else None


def artist_profile(params):
    missing = {"source": SOURCE, "matched": False}
    credit, track = params.get("artist_name"), params.get("track") or {}
    identity = params.get("artist_id")
    if not identity:
        identity = find_artist(search_recordings(track, credit), track, credit)
    if not identity or not identity.isascii() or not identity.isdecimal():
        return missing

    data = (request("/api/artist/head/info/get", {"id": identity}).get("data") or {}).get("artist") or {}
    if str(data.get("id")) != identity:
        return missing
    portrait = (data.get("avatar") or data.get("cover") or "").replace("http://", "https://", 1)
    parsed = urlsplit(portrait)
    if parsed.scheme != "https" or not (parsed.hostname or "").endswith(".music.126.net"):
        portrait = ""
    return {"source": SOURCE, "matched": True, "id": identity, "image_url": portrait,
            "description": (data.get("briefDesc") or "").strip()[:12000],
            "url": f"{BASE}/artist/desc?id={identity}"}


def main():
    for line in sys.stdin:
        message = json.loads(line)
        method = message["method"]
        response = {"id": message["id"]}
        try:
            if method == "manifest":
                response["result"] = MANIFEST
            elif method == "contract":
                response["result"] = {"version": 1, "methods": ["health", "artist_profile", "lyric_lookup"]}
            elif method == "health":
                response["result"] = {"status": "ready", "ok": True, "connected": True}
            elif method == "artist_profile":
                response["result"] = artist_profile(message.get("params") or {})
            elif method == "lyric_lookup":
                response["result"] = lyric_lookup(message.get("params") or {})
            else:
                response["error"] = {"code": "method_not_found", "message": "此插件仅提供歌手公开资料"}
        except (OSError, ValueError, TypeError, KeyError):
            response["error"] = {"code": "provider_error", "message": "网易云音乐公开资料暂时无法读取"}
        print(json.dumps(response, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
