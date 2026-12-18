"""A local JSON-lines connector with a non-QR account and PCM playback."""
import json
import pathlib
import re
import sys

directory = pathlib.Path(__file__).resolve().parent
manifest = json.loads((directory / "manifest.json").read_text())
source = manifest["id"]
account = False

upstream = {
    "track": "b-side-17",
    "name": "Cerulean Signal",
    "release": {"catalog_number": f"{source}-edition-4", "caption": "Night Flight", "ean": "0036000291452"},
    "contributors": [{"code": f"{source}-artist-9", "displayName": "North Station"}],
    "codes": {"recording": "US-QA1-26-12345"},
    "audio": {"seconds": 12.0, "trackIndex": 1},
}


def normalize(item):
    release = item["release"]
    credits = [{"id": row["code"], "name": row["displayName"]} for row in item["contributors"]]
    return {
        "id": f"{source}:{item['track']}", "source": source, "title": item["name"],
        "artist": " / ".join(row["name"] for row in credits), "album": release["caption"],
        "album_artist": credits[0]["name"], "duration": item["audio"]["seconds"],
        "track_number": item["audio"]["trackIndex"], "disc_number": 1, "available": True,
        "recording_id": f"{source}:{item['track']}", "cover_url": "https://artwork.invalid/flight.jpg",
        "format": "wav", "sample_rate": 48000, "bit_depth": 16, "channels": 2,
        "bitrate": 1536000, "created_at": 1760000000,
        "provider_data": {
            "release_id": release["catalog_number"], "artist_credits": credits,
            "artist_ids": [row["id"] for row in credits],
            "identifiers": {"isrc": re.sub(r"[^A-Z0-9]", "", item["codes"]["recording"]),
                            "upc": release["ean"]},
            "provider_metadata": {"matched": True, "source": source},
            "provider_replay_gain": {"gain_db": 1.0, "sample_peak": 0.82, "reference_lufs": -18},
            "quality_hint": {"quality": "studio_pcm", "label": "Studio PCM"},
        },
    }


def dispatch(method, params):
    global account
    track = normalize(upstream)
    playlist = {"id": "favorites", "source": source, "kind": "created", "name": "On rotation",
                "track_count": 2, "cover_url": None}
    second = dict(track, id=f"{source}:online-only", recording_id=f"{source}:online-only", title="Blue Horizon")
    second["provider_data"] = dict(track["provider_data"], identifiers={"isrc": "USQA12612346"})
    if method == "manifest":
        return manifest
    if method == "health":
        return {"status": "ready", "authenticated": account,
                "account_context": "fixture-account" if account else "anonymous"}
    if method == "login_start":
        account = params.get("type") == "access_key" and params.get("credentials", {}).get("key") == "fixture-key"
        return {"status": "authenticated" if account else "refused", "login_type": "access_key"}
    if not account and source == "mock_streaming_b":
        raise ValueError("fixture authentication required")
    if method == "track_lookup":
        if params["track_id"] not in (track["id"], second["id"]):
            raise ValueError("track is absent")
        return {"track": second if params["track_id"] == second["id"] else track}
    if method == "search":
        return {"items": [track], "total": 1}
    if method == "playlists":
        return {"items": [playlist], "next_page": None}
    if method == "playlist_tracks":
        page = params["page"]
        return {"playlist_id": params["playlist_id"], "items": [track if page == 1 else second],
                "total": 2, "next_page": 2 if page == 1 else None}
    if method == "recommendations":
        return {"items": [track], "sections": [{"id": "daily", "title": "Daily rotation", "items": [track, second]}]}
    if method == "qualities":
        return {"items": manifest["quality_options"]}
    if method == "resolve":
        assert params["quality"] == "studio_pcm"
        return {"url": (directory / "audio-url.txt").read_text().strip(), "quality": "studio_pcm",
                "format": "wav", "duration": 12, "sample_rate": 48000, "bit_depth": 16,
                "channels": 2, "verified": True, "expires_in": 120, "cache_allowed": True, "download_allowed": True,
                "recording_id": track["recording_id"], "provider_replay_gain": track["provider_data"]["provider_replay_gain"]}
    if method == "related_catalog":
        kind = params["kind"]
        artist = track["provider_data"]["artist_credits"][0]
        entity = track["provider_data"]["release_id"] if kind == "album" else artist["id"]
        return {"source": source, "kind": kind, "matched": True, "page": params["page"],
                "anchor": track, "items": [track], "total": 1, "artists": [artist],
                "collection": {"id": entity, "name": track["album"] if kind == "album" else artist["name"]}}
    if method == "metadata":
        return {"source": source, "matched": True, "track": track}
    raise ValueError("unsupported fixture method")


for line in sys.stdin:
    request = json.loads(line)
    response = {"id": request["id"]}
    try:
        response["result"] = dispatch(request["method"], request.get("params", {}))
    except (AssertionError, OSError, ValueError) as error:
        response["error"] = {"code": "fixture_error", "message": str(error)}
    print(json.dumps(response), flush=True)
