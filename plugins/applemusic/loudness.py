"""Read the original ALAC track's BS.1770 measurement from its MP4 boxes."""

from io import BytesIO
from struct import unpack


def child(file, start, end, name):
    while start + 8 <= end:
        file.seek(start)
        data = file.read(8)
        if len(data) != 8:
            return None
        size, kind = unpack(">I4s", data)
        header = 8
        if size == 1:
            if start + 16 > end:
                return None
            data = file.read(8)
            if len(data) != 8:
                return None
            size, = unpack(">Q", data)
            header = 16
        elif size == 0:
            size = end - start
        if size < header or start + size > end:
            return None
        if kind == name:
            return start + header, start + size
        start += size
    return None


def programme_loudness(data):
    if len(data) < 4 or data[0] not in (0, 1):
        return None
    version = data[0]
    offset = 4
    if version and len(data) == offset:
        return None
    sets = (data[offset] & 63) if version else 1
    offset += version
    for _ in range(sets):
        if offset + version + 7 > len(data):
            return None
        eq = (data[offset] & 63) if version else 0
        offset += version
        downmix_and_drc = int.from_bytes(data[offset:offset + 2], "big") & 0x1FFF
        count = data[offset + 6]
        offset += 7
        end = offset + 3 * count
        if end > len(data):
            return None
        if eq == 0 and downmix_and_drc == 0:
            for index in range(offset, end, 3):
                method, value, system = data[index:index + 3]
                if method == 1 and system >> 4 == 2:
                    return -57.75 + 0.25 * value
        offset = end
    return None


def track_loudness(file, length):
    """Follow only the metadata boxes, seeking past sample tables and media."""
    bounds = (0, length)
    for name in (b"moov", b"trak", b"udta", b"ludt", b"tlou"):
        bounds = child(file, *bounds, name)
        if bounds is None:
            return None
    start, end = bounds
    if end - start > 65536:
        return None
    file.seek(start)
    return programme_loudness(file.read(end - start))


def staged_loudness(path, size):
    try:
        with path.open("rb") as file:
            return track_loudness(file, size)
    except (OSError, ValueError):
        return None


def init_loudness(data):
    return track_loudness(BytesIO(data), len(data))
