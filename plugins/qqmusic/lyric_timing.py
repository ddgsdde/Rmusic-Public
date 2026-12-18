"""Decode already-decrypted QRC. Never manufacture word times from line length."""
from __future__ import annotations

import re
import xml.etree.ElementTree as ET
from lyric_matching import label


LRC_TIME = re.compile(r"\[(\d{1,3}):(\d{2}(?:[.:]\d+)?)\]")
INSTRUMENTAL_NOTICE = re.compile(r"^(?:纯音乐(?:[，, ]?请(?:您)?欣赏|[，, ]?无歌词)?|此歌曲为没有填词的纯音乐(?:[，, ]?请您欣赏)?)[。.!！]?$", re.M)
LYRIC_CREDIT = re.compile(r"^(?:(?:作词|作曲|编曲|制作人|混音|母带|演唱|词|曲|lyricist|composer|written by)\s*[:：]|此歌曲为未填写歌词)")


def instrumental_notice(document):
    return not core_lines(document) and any(INSTRUMENTAL_NOTICE.fullmatch(label(LRC_TIME.sub("", line)))
                                            for line in (document.get("text") or "").splitlines())


def core_lines(document):
    rows = []
    text = line_lyrics(document.get("text") or "")
    for line in text.splitlines():
        stamps = LRC_TIME.findall(line)
        body = label(LRC_TIME.sub("", line)).strip()
        if body.startswith("[") or LYRIC_CREDIT.match(body) or INSTRUMENTAL_NOTICE.fullmatch(body):
            continue
        key = "".join(char for char in body if char.isalnum())
        if not key:
            continue
        if stamps:
            rows.extend((int(minutes) * 60 + float(seconds.replace(":", ".")), key) for minutes, seconds in stamps)
        else:
            rows.append((None, key))
    if rows and all(time is not None for time, _ in rows):
        rows.sort(key=lambda row: row[0])
    return rows


def equivalent_lyrics(first, second):
    left, right = core_lines(first), core_lines(second)
    offset = ((first.get("offset_ms") or 0) - (second.get("offset_ms") or 0)) / 1000
    # QQ reissues can add a few opening credit rows. Require a common vocal
    # onset and an aligned body through the last line, never a substring match.
    size = min(len(left), len(right)) - 1
    if (size >= 8 and abs(len(left) - len(right)) <= 2 and left[0][0] == right[0][0] == 0
            and all(at is not None for at, _ in left + right)
            and max(left[-size - 1][0], right[-size - 1][0]) <= 10
            and min(left[-size][0], right[-size][0]) >= 1):
        a, b = left[-size:], right[-size:]
        distinct = len({key for _, key in a})
        if a[0][1] == b[0][1] and a[-1][1] == b[-1][1] and distinct >= 4:
            mismatches = sum(x != y for (_, x), (_, y) in zip(a, b))
            if not mismatches:
                left, right = a, b
            elif mismatches == 1 and size >= 32 and distinct >= 10:
                # Allow one transcription difference only for effectively identical clocks.
                return all(abs(x - y + offset) <= .2 for (x, _), (y, _) in zip(a, b))
    if len(left) < 2 or [key for _, key in left] != [key for _, key in right]:
        return False
    return all(a is None or b is None or abs(a - b + offset) <= 1.2
               for (a, _), (b, _) in zip(left, right))


def lyric_quality(document):
    rows = core_lines(document)
    words = document.get("word_timing") or []
    return bool(words), bool((document.get("translation") or "").strip()), len(words), sum(time is not None for time, _ in rows), len(rows)


def is_qrc_xml(raw: str) -> bool:
    return bool(raw and re.match(r"\s*\ufeff?\s*(?:<\?xml[^>]*>\s*)?<QrcInfos\b", raw, re.I))


def line_lyrics(raw: str) -> str:
    if (not raw or is_qrc_xml(raw) or re.search(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]", raw)
            or re.match(r"\s*\ufeff?\s*<[/!?A-Za-z][^>]*>", raw)
            or re.search(r"(?m)^\[(?:\d+),(?:\d+)\].*\(\d+,\d+\)", raw)
            or re.fullmatch(r"[0-9A-Fa-f]{128,}", raw.strip())):
        return ""
    return raw


def qrc_lines(raw: str) -> list[dict] | None:
    if not raw or len(raw.encode("utf-8")) > 1_048_576:
        return None
    raw = raw.strip().lstrip("\ufeff").lstrip()
    if raw.startswith("<"):
        if re.search(r"<!\s*(DOCTYPE|ENTITY)", raw, re.I):
            return None
        try:
            # QQ sometimes puts a literal ampersand in LyricContent.
            escaped = re.sub(r"&(?!amp;|lt;|gt;|apos;|quot;|#\d+;|#x[0-9a-fA-F]+;)", "&amp;", raw)
            root = ET.fromstring(escaped)
        except ET.ParseError:
            return None
        lyric = root.find(".//Lyric_1")
        if lyric is None:
            return None
        raw = lyric.get("LyricContent", "")
    stamps = list(re.finditer(r"\[(\d+),(\d+)\]", raw))
    if not stamps or len(stamps) > 2000:
        return None
    lines, total = [], 0
    for i, stamp in enumerate(stamps):
        start, span = map(int, stamp.groups())
        if start + span > 86_400_000:
            return None
        body = raw[stamp.end():stamps[i + 1].start() if i + 1 < len(stamps) else len(raw)]
        matches = list(re.finditer(r"(.*?)\((\d+),(\d+)\)", body, re.S))
        if not matches or len(matches) > 500 or body[matches[-1].end():].strip():
            return None
        words, previous = [], start
        for match in matches:
            text, time, duration = match.groups()
            time, duration = int(time), int(duration)
            if time < previous or time + duration > 86_400_000:
                return None
            previous = time
            if text and not line_lyrics(text):
                return None
            if text:
                words.append({"time": time / 1000, "duration": duration / 1000, "text": text})
        if not words:
            continue
        total += len(words)
        if total > 20_000:
            return None
        lines.append({"time": start / 1000, "text": "".join(w["text"] for w in words), "words": words})
    return lines or None


def line_lrc(lines: list[dict]) -> str:
    return "\n".join(f"[{int(v['time'] // 60):02d}:{v['time'] % 60:06.3f}]{v['text']}" for v in lines)


def lyric_document(result) -> dict | None:
    lines = qrc_lines(result.lyric)
    if lines is None:
        return None
    def translated(raw):
        parsed = qrc_lines(raw)
        return line_lrc(parsed) if parsed else line_lyrics(raw)
    return {"format": "lrc", "text": line_lrc(lines), "word_timing": lines,
            "timing_source": "provider_words", "translation": translated(result.trans),
            "romanization": translated(result.roma), "offset_ms": 0, "source": "qqmusic"}
