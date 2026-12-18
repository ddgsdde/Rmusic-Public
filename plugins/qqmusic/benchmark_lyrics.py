"""Repeat a bounded, anonymous lyrics benchmark against a read-only Core library."""
import argparse
import asyncio
import hashlib
import heapq
import json
import sqlite3
import time
from collections import Counter
from contextlib import closing
from pathlib import Path

from lyric_matching import instrumental_track
from lyric_timing import core_lines, instrumental_notice
from provider import Provider, ProviderError, RatelimitedError


class Probe(Provider):
    async def lyrics_by_mid(self, mid):
        doc = await super().lyrics_by_mid(mid)
        self.notices.append(instrumental_notice(doc))
        return doc


def sample(database, limit, seed):
    # Sort only IDs. Do not export the library, authentication or any lyric text.
    with closing(sqlite3.connect(database.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        db.row_factory = sqlite3.Row
        ids = db.execute("SELECT id FROM tracks WHERE source='local' AND available=1 AND duration>0")
        keys = heapq.nsmallest(limit, (
            (hashlib.sha256((seed + row["id"]).encode()).hexdigest(), row["id"]) for row in ids
        ))
        for digest, key in keys:
            row = db.execute("""SELECT id,title,artist,album,duration,track_number,disc_number,provider_data,source
                                FROM tracks WHERE id=?""", (key,)).fetchone()
            if not row:
                continue
            track = dict(row)
            data = json.loads(track.pop("provider_data") or "{}") or {}
            track["provider_data"] = {k: data.get(k) for k in (
                "artist_credits", "identifiers", "release_date", "subtitle", "cached_from")}
            yield digest[:12], track


async def run(args):
    counts = Counter()
    provider = Probe(args.state, anonymous=True)
    try:
        for key, track in sample(args.library, args.limit, args.seed):
            provider.notices = []
            started = time.monotonic()
            try:
                doc = await asyncio.wait_for(provider.dispatch("lyric_lookup", {"track": track}), timeout=32)
                match = doc.get("match") or {}
                if match.get("status") == "matched" and len(core_lines(doc)) >= 2:
                    status = "word" if doc.get("word_timing") else "line"
                elif instrumental_track(track) or (provider.notices and all(provider.notices)):
                    status = "instrumental"
                elif match.get("status") == "ambiguous":
                    status = "ambiguous"
                else:
                    status = "missing"
            except RatelimitedError:
                status = "rate_limited"
            except ProviderError as exc:
                status = "rate_limited" if "rate_limit" in str(exc.code) else "provider_error"
            except Exception as exc:
                status = "error_" + type(exc).__name__
            counts[status] += 1
            print(key, status, round(time.monotonic() - started, 2), flush=True)
            if status == "rate_limited":
                break
    finally:
        await provider.close()
    total = sum(counts.values())
    print(json.dumps(dict(counts, total=total, hits=counts["word"] + counts["line"],
                          non_instrumental=total - counts["instrumental"]), sort_keys=True))
    if not total or counts["rate_limited"]:
        raise SystemExit(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("library", type=Path)
    parser.add_argument("--state", type=Path, required=True, help="Dedicated anonymous request budget directory")
    parser.add_argument("--limit", type=int, default=40)
    parser.add_argument("--seed", default="batch-v1")
    args = parser.parse_args()
    if not 1 <= args.limit <= 200:
        parser.error("Expected --limit between 1 and 200")
    asyncio.run(run(args))
