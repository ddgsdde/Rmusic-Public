"""Serve short-lived, verified ALAC files to Core over loopback."""
from __future__ import annotations

import asyncio
import concurrent.futures
import errno
import json
import os
import re
import secrets
import select
import shutil
import socket
import threading
import time
from collections import OrderedDict
from contextlib import asynccontextmanager
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from loudness import staged_loudness

EXPIRES = 120
MAX_FILE = 1024 * 1024 * 1024
CHUNK = 64 * 1024
READER_GRACE = 2.0
BUSY_COOLDOWN = 60


class PrefetchDeferred(Exception):
    pass


class MediaTooLarge(ValueError):
    pass


class MemoryStageFull(OSError):
    pass


def staging_size(audio_bytes):
    # The decrypted source and the remuxed copy coexist during preparation.
    return audio_bytes * 2 + 8 * 1024 * 1024


class DownloadSlots:
    def __init__(self):
        self.limit = 1
        self.active = 0
        self.foreground_waiters = 0
        self.prefetch = None
        self.serial_until = 0.0
        self.changed = asyncio.Event()

    def configure(self, limit):
        if self.limit != limit:
            self.limit = limit
            if limit == 1 and self.prefetch is not None:
                self.prefetch.cancel()
            self.changed.set()

    def busy(self):
        self.serial_until = time.monotonic() + BUSY_COOLDOWN
        if self.prefetch is not None:
            self.prefetch.cancel()
        self.changed.set()

    @asynccontextmanager
    async def slot(self, priority):
        current = asyncio.current_task()
        prefetch = priority == "next"
        foreground = priority == "playback"
        self.foreground_waiters += foreground
        try:
            while True:
                remaining = self.serial_until - time.monotonic()
                limit = 1 if remaining > 0 else self.limit
                spare = self.active < max(1, limit - 1) and not self.foreground_waiters
                if prefetch and (limit == 1 or not spare or self.prefetch is not None):
                    raise PrefetchDeferred()
                if self.active < limit and (foreground or spare):
                    self.active += 1
                    if prefetch:
                        self.prefetch = current
                    break
                self.changed.clear()
                try:
                    await asyncio.wait_for(self.changed.wait(), remaining if remaining > 0 and self.limit > 1 else None)
                except TimeoutError:
                    pass
        finally:
            self.foreground_waiters -= foreground
            if foreground:
                self.changed.set()
        try:
            yield
        finally:
            self.active -= 1
            if self.prefetch is current:
                self.prefetch = None
            self.changed.set()


@dataclass(frozen=True)
class Asset:
    path: Path
    size: int
    etag: str
    audio: dict
    integrated_lufs: float | None = None


@dataclass
class PendingAsset:
    task: asyncio.Task[Asset]
    readers: int = 0
    reap: asyncio.TimerHandle | None = None


AAC_QUALITIES = ("aac", "aac-web", "aac-he", "aac-he-web")


async def probe(path: Path, quality: str) -> dict:
    executable = os.environ.get("RMUSIC_FFPROBE") or "ffprobe"
    proc = await asyncio.create_subprocess_exec(
        executable, "-v", "error", "-select_streams", "a:0", "-show_entries",
        "stream=codec_name,sample_rate,bits_per_raw_sample,channels,bit_rate",
        "-of", "json", str(path), stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL,
    )
    try:
        stdout, _ = await asyncio.wait_for(proc.communicate(), 4)
    finally:
        if proc.returncode is None:
            proc.kill()
            await proc.wait()
    if proc.returncode:
        raise ValueError("audio probe failed")
    stream = json.loads(stdout)["streams"][0]
    expected = "aac" if quality in AAC_QUALITIES else "alac"
    if stream.get("codec_name") != expected:
        raise ValueError(f"expected {expected} audio")
    rate = int(stream["sample_rate"])
    channels = int(stream["channels"])
    if expected == "aac":
        if not 0 < rate <= 192000 or not 0 < channels <= 8:
            raise ValueError("unexpected AAC audio properties")
        return {"sample_rate": rate, "channels": channels,
                "bitrate": int(stream.get("bit_rate") or 0), "verified": True}
    bits = int(stream["bits_per_raw_sample"])
    if (not 0 < rate <= 192000 or bits not in (16, 20, 24, 32)
            or not 0 < channels <= 8 or (quality == "alac-hires" and rate <= 48000)
            or (quality == "alac-lossless" and rate > 48000)):
        raise ValueError("unexpected audio format or quality")
    return {"sample_rate": rate, "bit_depth": bits, "channels": channels,
            "bitrate": int(stream.get("bit_rate") or 0), "verified": True}


def byte_range(value: str, length: int) -> tuple[int, int]:
    matched = re.fullmatch(r"bytes=([0-9]{0,20})-([0-9]{0,20})", value)
    if not matched or not any(matched.groups()):
        raise ValueError("invalid range")
    begin, end = matched.groups()
    if not begin:
        count = int(end)
        if not count:
            raise ValueError("invalid suffix")
        return max(0, length - count), length - 1
    start = int(begin)
    stop = min(length - 1, int(end)) if end else length - 1
    if start > stop:
        raise ValueError("range outside file")
    return start, stop


class MediaStage:
    def __init__(self, work: Path, download, slots):
        self.work = work
        self.download = download
        self.loop = asyncio.get_running_loop()
        self.slots = slots
        self.assets: OrderedDict = OrderedDict()
        self.tickets: dict = {}
        self.jobs: dict[tuple[str, str], PendingAsset] = {}
        self.server = self._serve()
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def _serve(self):
        stage = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_args):
                # The local URL is a bearer capability.
                pass

            def do_HEAD(self):
                self.send_asset(head=True)

            def do_GET(self):
                self.send_asset(head=False)

            def await_result(self, coroutine):
                future = asyncio.run_coroutine_threadsafe(coroutine, stage.loop)
                try:
                    while True:
                        try:
                            return future.result(timeout=0.25)
                        except concurrent.futures.TimeoutError:
                            if future.done():
                                raise
                            readable, _, _ = select.select([self.connection], [], [], 0)
                            if readable and not self.connection.recv(1, socket.MSG_PEEK):
                                raise ConnectionAbortedError
                finally:
                    if not future.done():
                        future.cancel()

            def send_asset(self, head):
                try:
                    memory = self.headers.get("X-RMusic-Memory-Stage", "")
                    opened = self.await_result(stage.open(self.path,
                        self.headers.get("X-RMusic-Original-Priority", "playback"),
                        int(memory) if memory.isascii() and memory.isdecimal() and len(memory) <= 12 else 0))
                except ConnectionAbortedError:
                    return
                except (PrefetchDeferred, concurrent.futures.CancelledError):
                    self.send_error(503, "Original prefetch deferred")
                    return
                except MediaTooLarge:
                    self.send_error(413, "Original exceeds the staging size limit")
                    return
                except TimeoutError:
                    self.send_error(504, "Original staging timed out")
                    return
                except Exception:
                    self.send_error(502, "ALAC preparation failed")
                    return
                if opened is None:
                    self.send_error(410, "Audio ticket expired")
                    return
                if len(opened) == 3:
                    self.send_playback(*opened, head)
                    return
                source, asset = opened
                with source:
                    range_header = self.headers.get("Range")
                    if_range = self.headers.get("If-Range")
                    partial = range_header and (not if_range or if_range == asset.etag)
                    try:
                        start, end = byte_range(range_header, asset.size) if partial else (0, asset.size - 1)
                    except ValueError:
                        self.send_response(416)
                        self.send_header("Content-Range", f"bytes */{asset.size}")
                        self.send_header("Content-Length", "0")
                        self.end_headers()
                        return
                    length = end - start + 1
                    self.send_response(206 if partial else 200)
                    self.send_header("Content-Type", "audio/mp4")
                    self.send_header("Content-Length", str(length))
                    self.send_header("Accept-Ranges", "bytes")
                    self.send_header("ETag", asset.etag)
                    if asset.integrated_lufs is not None:
                        self.send_header("X-RMusic-Integrated-Lufs", str(asset.integrated_lufs))
                    self.send_header("X-RMusic-Staged-File", f"{asset.path.parent.name}/{asset.path.name}")
                    if asset.path.parent.parent != stage.work:
                        self.send_header("X-RMusic-Staged-Tier", "memory")
                    if partial:
                        self.send_header("Content-Range", f"bytes {start}-{end}/{asset.size}")
                    self.end_headers()
                    if not head:
                        source.seek(start)
                        try:
                            while length:
                                data = source.read(min(length, CHUNK))
                                if not data:
                                    break
                                self.wfile.write(data)
                                length -= len(data)
                        except OSError:
                            return

            def send_playback(self, playback, size, etag, head):
                range_header = self.headers.get("Range")
                partial = range_header and self.headers.get("If-Range", etag) == etag
                try:
                    start, end = byte_range(range_header, size) if partial else (0, size - 1)
                except ValueError:
                    self.send_response(416)
                    self.send_header("Content-Range", f"bytes */{size}")
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return
                stream = playback.read(start, end)
                headers_sent = False

                async def first():
                    data = await anext(stream)
                    return data, playback.source_loudness()

                try:
                    data, integrated_lufs = (None, None) if head else self.await_result(first())
                    self.send_response(206 if partial else 200)
                    self.send_header("Content-Type", "audio/mp4")
                    self.send_header("Content-Length", str(end - start + 1))
                    self.send_header("Accept-Ranges", "bytes")
                    self.send_header("ETag", etag)
                    if integrated_lufs is not None:
                        self.send_header("X-RMusic-Integrated-Lufs", str(integrated_lufs))
                    if partial:
                        self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
                    self.end_headers()
                    headers_sent = True
                    while data is not None:
                        self.wfile.write(data)
                        data = self.await_result(anext(stream, None))
                except OSError:
                    return
                except Exception:
                    if not headers_sent:
                        self.send_error(502, "ALAC playback preparation failed")
                finally:
                    try:
                        self.await_result(stream.aclose())
                    except (OSError, RuntimeError):
                        pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        server.daemon_threads = True
        return server

    def issue(self, key: tuple[str, str], playback=None, *, original=None, memory=None) -> tuple[str, Asset | None]:
        self.prune()
        if len(self.tickets) >= 64:
            del self.tickets[next(iter(self.tickets))]
        path = "/" + secrets.token_urlsafe(24)
        self.tickets[path] = (time.monotonic() + EXPIRES, key, playback, original, memory)
        entry = self.assets.get(key) if playback is None else None
        return f"http://127.0.0.1:{self.server.server_port}{path}", entry[1] if entry else None

    def forget(self, key):
        _, asset = self.assets.pop(key)
        shutil.rmtree(asset.path.parent, ignore_errors=True)

    def prune(self):
        now = time.monotonic()
        self.tickets = {path: entry for path, entry in self.tickets.items() if entry[0] > now}
        total = sum(asset.size for _, asset in self.assets.values())
        for key, (expires, asset) in list(self.assets.items()):
            job = self.jobs.get(key)
            if job is not None and job.readers:
                continue
            if expires <= now or len(self.assets) > 3 or total > MAX_FILE:
                self.forget(key)
                total -= asset.size

    async def prepare(self, key, original, priority, memory, reserved) -> Asset:
        async with self.slots.slot(priority):
            self.prune()
            roots = (memory, self.work) if memory is not None and reserved > staging_size(0) else (self.work,)
            for root in roots:
                temp = root / secrets.token_hex(12)
                media = temp / "track.m4a"
                try:
                    temp.mkdir(mode=0o700, parents=True)
                    if root == memory:
                        await self.download(original, media, reserved)
                    else:
                        await self.download(original, media)
                    size = media.stat().st_size
                    if size > MAX_FILE:
                        raise MediaTooLarge("Original exceeds the staging size limit")
                    if size == 0:
                        raise ValueError("Empty original audio file")
                    if key[1] in AAC_QUALITIES:
                        audio, integrated_lufs = await probe(media, key[1]), None
                    else:
                        audio, integrated_lufs = await asyncio.gather(
                            probe(media, key[1]), asyncio.to_thread(staged_loudness, media, size),
                        )
                    asset = Asset(media, size, f'"{temp.name}"', audio, integrated_lufs)
                    self.assets[key] = (time.monotonic() + EXPIRES, asset)
                    self.prune()
                    self.loop.call_later(EXPIRES, self.prune)
                    return asset
                except BaseException as error:
                    shutil.rmtree(temp, ignore_errors=True)
                    if root != memory or not (isinstance(error, MemoryStageFull)
                            or isinstance(error, OSError) and error.errno == errno.ENOSPC):
                        raise

    async def open(self, path, priority="playback", reserved=0):
        self.prune()
        entry = self.tickets.get(path)
        if entry is None:
            return None
        _, key, playback, original, memory = entry
        if playback is not None:
            return playback, playback.size, f'"{path[1:]}"'
        if key in self.assets:
            _, asset = self.assets[key]
            try:
                source = asset.path.open("rb")
            except FileNotFoundError:
                self.forget(key)
            else:
                self.assets.move_to_end(key)
                return source, asset

        if key not in self.jobs:
            self.jobs[key] = PendingAsset(asyncio.create_task(self.prepare(key, original, priority, memory, reserved)))
        job = self.jobs[key]
        if priority == "playback" and self.slots.prefetch is job.task and not job.task.cancelling():
            self.slots.prefetch = None
        if job.reap is not None:
            job.reap.cancel()
            job.reap = None
        job.readers += 1
        try:
            asset = await asyncio.shield(job.task)
            self.assets.move_to_end(key)
            # Keep the staged name until callers waiting on this job have opened their files.
            return asset.path.open("rb"), asset
        except asyncio.CancelledError:
            if priority != "playback" or not job.task.cancelled() or asyncio.current_task().cancelling():
                raise
        finally:
            job.readers -= 1
            if job.readers == 0 and self.jobs.get(key) is job:
                if job.task.done():
                    self.reap_job(key, job)
                    self.prune()
                else:
                    # Decoder seeks reconnect briefly to the same in-flight original.
                    job.reap = self.loop.call_later(READER_GRACE, self.reap_job, key, job)
        if self.jobs.get(key) is job:
            del self.jobs[key]
        return await self.open(path, priority, reserved)

    def reap_job(self, key, job: PendingAsset):
        if self.jobs.get(key) is not job or job.readers:
            return
        del self.jobs[key]
        if not job.task.done():
            job.task.cancel()
        elif not job.task.cancelled():
            job.task.exception()

    async def close(self):
        self.tickets.clear()
        pending = list(self.jobs.values())
        self.jobs.clear()
        for entry in pending:
            if entry.reap is not None:
                entry.reap.cancel()
        tasks = [entry.task for entry in pending]
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)
        await asyncio.to_thread(self.server.shutdown)
        self.server.server_close()
        for key in list(self.assets):
            self.forget(key)
