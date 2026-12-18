"""Expose the selected ALAC rendition as a seekable fragmented MP4."""

import asyncio
from bisect import bisect_right
from collections import OrderedDict
from contextlib import AsyncExitStack, aclosing
from copy import copy
from dataclasses import dataclass
from struct import pack, unpack_from
from time import monotonic

from loudness import init_loudness


def box(data, name):
    offset = 0
    while offset + 8 <= len(data):
        size, kind = unpack_from(">I4s", data, offset)
        if size < 8 or offset + size > len(data):
            break
        if kind == name:
            return data[offset + 8:offset + size]
        offset += size
    raise ValueError(f"ALAC initialization missing {name.decode()}")


def segment_index(init, segments, offsets, media_size):
    track = box(box(init, b"moov"), b"trak")
    track_header = box(track, b"tkhd")
    media_header = box(box(track, b"mdia"), b"mdhd")
    track_id = unpack_from(">I", track_header, 20 if track_header[0] == 1 else 12)[0]
    timescale = unpack_from(">I", media_header, 20 if media_header[0] == 1 else 12)[0]
    index = bytearray(pack(">I4sIIIIIHH", 32 + 12 * len(segments), b"sidx", 0,
                           track_id, timescale, 0, 0, 0, len(segments)))
    # Give seekable MP4 readers the complete index before the first audio packet.
    elapsed = 0.0
    last = 0
    for segment, start, end in zip(segments, offsets, (*offsets[1:], media_size), strict=True):
        elapsed += segment.duration
        timestamp = round(elapsed * timescale)
        index += pack(">III", end - start, timestamp - last, 0x90000000)
        last = timestamp
    return bytes(index)


class FragmentBuffer:
    def __init__(self, limit):
        self.limit = limit
        self.size = 0
        self.parts = OrderedDict()

    def get(self, key):
        data = self.parts.get(key)
        if data is not None:
            self.parts.move_to_end(key)
        return data

    def put(self, key, data):
        if len(data) > self.limit:
            return
        previous = self.parts.pop(key, b"")
        self.size += len(data) - len(previous)
        self.parts[key] = data
        while self.size > self.limit:
            self.size -= len(self.parts.popitem(last=False)[1])


class PlaybackBuffer:
    def __init__(self):
        self.prefixes = FragmentBuffer(4 * 1024 * 1024)
        self.recent = FragmentBuffer(8 * 1024 * 1024)


def playback_wrapper(wrapper):
    if wrapper is None:
        return None
    scoped = copy(wrapper)
    guard = asyncio.Lock()
    cached_key, cached_context, expires = None, None, 0.0

    async def get_context(media_id, key_uri):
        nonlocal cached_key, cached_context, expires
        # Independent HTTP ranges have separate decoders for the same rendition.
        # Reuse the authorized context in memory within this playback only.
        async with guard:
            key = (media_id, key_uri)
            if key != cached_key or monotonic() >= expires:
                cached_context = await wrapper.get_context(media_id, key_uri)
                cached_key = key
                expires = monotonic() + 90
            return cached_context

    scoped.get_context = get_context
    return scoped


@dataclass(frozen=True)
class Playback:
    source: object
    manifest: object
    offsets: tuple[int, ...]
    media_size: int
    wrapper: object
    buffer: PlaybackBuffer
    media_identity: tuple

    @property
    def index_size(self):
        return 32 + 12 * len(self.offsets)

    @property
    def size(self):
        return self.media_size + self.index_size

    @classmethod
    async def prepare(cls, source, wrapper, max_size, buffer=None):
        manifest = await source.get_manifest()
        segments = manifest.segments
        if not manifest.is_endlist or not segments:
            raise ValueError("ALAC playback requires a completed media playlist")
        section = segments[0].init_section
        if not section or not section.byterange:
            raise ValueError("ALAC playback has no byte-range initialization segment")
        length, _, start = section.byterange.partition("@")
        offset = int(length)
        if int(start or 0) != 0 or offset <= 0:
            raise ValueError("ALAC playback has a noncontiguous initialization segment")
        offsets = []
        for segment in segments:
            init = segment.init_section
            if (not init or init.absolute_uri != section.absolute_uri or init.byterange != section.byterange
                    or segment.absolute_uri != section.absolute_uri or not segment.byterange
                    or segment.discontinuity or segment.gap_tag):
                raise ValueError("ALAC playback requires one contiguous MP4 rendition")
            length, _, start = segment.byterange.partition("@")
            if int(start or offset) != offset or int(length) <= 0:
                raise ValueError("ALAC playback contains a noncontiguous fragment")
            offsets.append(offset)
            offset += int(length)
        if offset + 32 + 12 * len(offsets) > max_size or len(offsets) > 65535:
            raise ValueError("ALAC playback exceeds the media size limit")
        identity = (section.absolute_uri, getattr(source, "audio_group", None))
        return cls(source, manifest, tuple(offsets), offset, playback_wrapper(wrapper),
                   buffer if buffer is not None else PlaybackBuffer(), identity)

    def fragment_key(self, index):
        start = 0 if index < 0 else self.offsets[index]
        end = self.offsets[index + 1] if index + 1 < len(self.offsets) else self.media_size
        return self.media_identity, start, end

    def fragment_buffer(self, index):
        return self.buffer.prefixes if index <= 0 else self.buffer.recent

    def source_loudness(self):
        init = self.buffer.prefixes.get(self.fragment_key(-1))
        return init_loudness(init) if init is not None else None

    async def stream_parts(self, first, stop):
        from gamdl.stream import Streamer

        part = copy(self.source)
        playlist = copy(self.manifest)
        playlist.segments = self.manifest.segments[first:stop]
        first_segment = copy(playlist.segments[0])
        first_segment.byterange = f"{first_segment.byterange.split('@', 1)[0]}@{self.offsets[first]}"
        playlist.segments[0] = first_segment

        async def get_manifest():
            return playlist

        # The original initialization segment is still needed to decode a later fragment.
        part.get_manifest = get_manifest
        async with AsyncExitStack() as resources:
            stream = await resources.enter_async_context(Streamer(part, wrapper_api=self.wrapper, concurrency=1))
            if stream.decryption_method == "none" and not part.drm_free:
                raise ValueError("ALAC playback has no readable audio rendition")
            init = await anext(stream, b"")
            if len(init) < self.offsets[0]:
                raise OSError("ALAC initialization ended before its declared length")
            if len(init) != self.offsets[0] or init[4:8] != b"ftyp":
                raise ValueError("ALAC initialization does not match its byte range")
            yield init
            tail = b""
            for index in range(first, stop):
                _, start, end = self.fragment_key(index)
                size = end - start
                if len(tail) < size:
                    pieces = [tail]
                    length = len(tail)
                    while length < size:
                        chunk = await anext(stream, b"")
                        if not chunk:
                            raise OSError("ALAC fragment ended before its declared length")
                        pieces.append(chunk)
                        length += len(chunk)
                    tail = b"".join(pieces)
                data, tail = tail[:size], tail[size:]
                yield data

    async def buffered_parts(self, first, stop, include_init):
        from gamdl.api.exceptions import GamdlApiResponseError, GamdlTransportError

        init_key = self.fragment_key(-1)
        if include_init and (init := self.buffer.prefixes.get(init_key)) is not None:
            yield -1, init
            include_init = False
        index = first
        retry_delays = (0.25, 0.8)
        failures = 0
        while index < stop or include_init:
            key = self.fragment_key(index)
            if not include_init and (data := self.fragment_buffer(index).get(key)) is not None:
                yield index, data
                index += 1
                failures = 0
                continue
            through = index + 1
            while through < stop and self.fragment_key(through) not in self.fragment_buffer(through).parts:
                through += 1
            try:
                async with aclosing(self.stream_parts(index, through)) as stream:
                    init = await anext(stream)
                    self.buffer.prefixes.put(init_key, init)
                    if include_init:
                        yield -1, init
                        include_init = False
                    while index < min(through, stop):
                        data = await anext(stream)
                        self.fragment_buffer(index).put(self.fragment_key(index), data)
                        yield index, data
                        index += 1
                        failures = 0
            except (OSError, GamdlTransportError, GamdlApiResponseError) as error:
                if isinstance(error, GamdlApiResponseError) and (
                    error.service != "wrapper" or error.status_code not in (502, 503, 504)
                ):
                    raise
                if failures == len(retry_delays):
                    raise
                # A fragment is published only after every byte has arrived. Reopen at its offset.
                await asyncio.sleep(retry_delays[failures])
                failures += 1

    async def read(self, start, end):
        shift = self.index_size
        first = max(0, bisect_right(self.offsets, start - shift) - 1)
        stop = bisect_right(self.offsets, end - shift)
        async with aclosing(self.buffered_parts(first, stop, start < self.offsets[0] + shift)) as parts:
            async for index, data in parts:
                if index < 0:
                    offset = 0
                    data += segment_index(data, self.manifest.segments, self.offsets, self.media_size)
                else:
                    offset = self.offsets[index] + shift
                yield data[max(0, start - offset):end - offset + 1]
