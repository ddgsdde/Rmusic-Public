"""Match a recording for lyric timing without inheriting release identity rules."""

import math
import re
import unicodedata
from functools import lru_cache
from typing import NamedTuple

from opencc import OpenCC

TRADITIONAL_HAN = re.compile(r"[\u3400-\u9fff]")
SIMPLIFIED = OpenCC("t2s")

VERSION_MARKERS = {
    "tv_size": r"\btv[\s-]*(?:size|edit|ver\.?|version)\b|テレビサイズ",
    "live": r"\blive\b(?=\s*(?:at\b|in\b|from\b|ver\b|version\b|(?:19|20)\d{2}\b|[)\]]|$))|[-–—(\[]\s*live\b|\bconcert\b|现场|現場|演唱会|演唱會|ライブ|라이브",
    "cover": r"\bcover\b|翻唱|カバー|カヴァー|커버",
    "instrumental": r"\b(?:inst|instrumental|karaoke|backing[ -]track)\b|伴奏|纯音乐|純音樂|カラオケ|반주",
    "acoustic": r"\b(?:acoustic|unplugged)\b|不插电|不插電",
    "remix": r"\bremix\b|混音版",
    "dj": r"(?:[-(\[]\s*|\b)dj\s*(?:版|mix\b|edit\b|[)\]]|$)",
    "medley": r"\bmedley\b|串烧|串燒",
    "remake": r"\b(?:remake|re[ -]?record(?:ed|ing)?)\b|重录|重錄",
    "remaster": r"\bremaster(?:ed)?\b|重制|重製|重新母带",
    "edit": r"\bedit\b|剪辑版|剪輯版",
    "demo": r"\bdemo\b|试听版|試聽版",
}
VERSION_MARKERS = {kind: re.compile(pattern) for kind, pattern in VERSION_MARKERS.items()}
ANNOTATION = re.compile(r"\(((?:[^()]|\([^()]*\))*)\)|\[([^\[\]]*)\]")
FEATURED = re.compile(r"(?:feat\.?|featuring|ft\.?)\s+(.+)")
BARE_FEATURED = re.compile(r"\s+(?:feat\.|featuring|ft\.)\s+([^()[\]]+)")
DASHES = str.maketrans("‐‑–—", "----")
TITLE_SUFFIX = re.compile(r"\s+-\s+([^()\[\]]+)$")
LIVE_LOCATION = re.compile(r"live\s+(?:at|in|from)\s+(.+)")
LIVE_VENUE_ALIASES = (
    (re.compile(r"\bsaitama\s+super\s+arena\b"), "さいたまスーパーアリーナ"),
)
RELEASE_FORMAT = re.compile(r"\s*[-–—]\s*(single|ep)$", re.I)
RELEASE_PACKAGE = re.compile(r"bonus track|(?:deluxe|expanded|standard|(?:\d+(?:st|nd|rd|th)\s+)?anniversary)(?:\s+(?:edition|version))?|single|ep|豪华版|周年纪念版")
WRAPPED_MIX = re.compile(r"\s+-\s*([^()]+?\bmix)\s*-$")
SOFT_VERSIONS = {"remaster", "edit", "package"}
COMPILATION = re.compile(r"\b(?:greatest hits|best of|collection|compilation)\b|精选|合辑|合集")
UNKNOWN_ARTISTS = {"", "unknown", "unknownartist", "未知艺术家", "艺人未标注"}
ISRC = re.compile(r"[A-Z]{2}[A-Z0-9]{3}[0-9]{7}")
BARCODE = re.compile(r"[0-9]{8,14}")
RELEASE_DATE = re.compile(r"\d{4}-\d{2}-\d{2}")
HAN_TRANSLATION = re.compile(r"[\u3400-\u9fff][\u3400-\u9fff\s·、！？，。]*")
SOUNDTRACK_CREDIT = re.compile(r"\s+音楽\s*:\s*.+$")
SOUNDTRACK_ANNOTATION = re.compile(r"《[^《》]+》\s*(?:電視劇|电视剧|電影|电影|動畫|动画|動漫|动漫|遊戲|游戏)\s*(?:主題曲|主题曲|插曲|片頭曲|片头曲|片尾曲|推廣曲|推广曲|OST)$", re.I)
VOCAL_CREDIT = re.compile(r"\s*(?:<vocal\b[^<>]+>|\(vocal\b[^()]+\))$")
# QQ profiles omit these official spellings. Scope aliases to the platform artist ID.
ARTIST_ALIASES = {
    "003jZtb429ZA3l": {"claireridgely"},
    "002pGGav2F4XUt": {"claireridgely"},
    "000nyXZj2d7Yku": {"sayakakanda", "kandasayaka"},
    "001fNHEf1SFEFN": {"邓紫棋", "鄧紫棋"},
    "000zhuhe1ZNaFl": {"yutakayamada"},
    "003J01X32ouYUF": {"isekaijoucho"},
    "002pm8ei1Jcjxy": {"koko"},
    "000oCQfT3kdonw": {"黄霄云", "黃霄雲", "huangxiaoyun"},
}


class LyricCandidate(NamedTuple):
    mid: str
    credits: list[dict]
    same_album: bool
    same_isrc: bool
    same_release: bool
    same_position: bool
    partial_credit: bool
    conflicting_position: bool
    exact_title: bool
    complete_title: bool
    delta: float
    same_versions: bool
    same_year: bool
    compilation: bool
    recording_version: frozenset


@lru_cache(maxsize=4096)
def simplified(value):
    return SIMPLIFIED.convert(value) if TRADITIONAL_HAN.search(value) else value


def label(value):
    return simplified(unicodedata.normalize("NFKC", str(value or "")).casefold().translate(DASHES).strip())


def name_key(value):
    return re.sub(r"[\s.'’\-]", "", label(value))


def recording_label(value):
    return WRAPPED_MIX.sub(r" (\1)", label(value))


def versions(value, *, release=False):
    value = recording_label(value)
    kinds = {kind for kind, pattern in VERSION_MARKERS.items() if pattern.search(value)}
    if not release and (suffix := TITLE_SUFFIX.search(value)) and RELEASE_PACKAGE.fullmatch(suffix[1]):
        kinds.add("package")
    for part in ANNOTATION.finditer(value):
        caption = (part[1] or part[2] or "").strip()
        if RELEASE_PACKAGE.fullmatch(caption):
            if not release:
                kinds.add("package")
            continue
        if VERSION_MARKERS["remix"].search(caption) or VERSION_MARKERS["dj"].search(part[0]):
            kinds.add(name_key(caption))
        if not any(pattern.search(part[0]) for pattern in VERSION_MARKERS.values()):
            if re.search(r"\b(?:version|ver)\b|\bmix$|版$", caption):
                kinds.add(name_key(part[0]))
    return kinds


def instrumental_track(track):
    subtitle = (track.get("provider_data") or {}).get("subtitle")
    return any(VERSION_MARKERS["instrumental"].search(label(value)) for value in (track.get("title"), subtitle))


def title_key(value):
    title = ANNOTATION.sub(lambda part: "" if versions(part[0]) else part[0], without_features(value))
    return "".join(char for char in without_version_suffix(title) if char.isalnum())


def without_version_suffix(title):
    return TITLE_SUFFIX.sub(lambda part: "" if versions(part[1]) or RELEASE_PACKAGE.fullmatch(part[1]) else part[0], title)


def title_segments(title):
    spaced = re.split(r"\s+/\s+", title)
    compact = title.split("/")
    if len(spaced) == 1 and len(compact) == 2 and localized_title_pair(*compact):
        return compact
    return spaced


def without_features(value):
    def without_credit(part):
        caption = (part[1] or part[2] or "").strip()
        return "" if FEATURED.fullmatch(caption) or SOUNDTRACK_ANNOTATION.fullmatch(caption) else part[0]

    return BARE_FEATURED.sub("", ANNOTATION.sub(without_credit, recording_label(value)))


def featured_names(title):
    text = label(title)
    return ([guest[1] for part in ANNOTATION.finditer(text)
             if (guest := FEATURED.fullmatch((part[1] or part[2] or "").strip()))]
            + [guest[1].strip() for guest in BARE_FEATURED.finditer(ANNOTATION.sub("", text))])


def recording_queries(track):
    title = (track.get("title") or "").strip()
    if not title or len(title) > 256:
        return ()
    artist = (track.get("artist") or "").strip()
    album = RELEASE_FORMAT.sub("", (track.get("album") or "").strip())
    soundtrack_title = ANNOTATION.sub(
        lambda part: "" if SOUNDTRACK_ANNOTATION.fullmatch((part[1] or part[2] or "").strip()) else part[0],
        unicodedata.normalize("NFKC", title),
    ).strip()
    title_search = f"{soundtrack_title} {artist}".strip() if soundtrack_title and soundtrack_title != unicodedata.normalize("NFKC", title) else f"{title} {artist}".strip()
    release_search = f"{title} {album}" if album and title_key(album) != title_key(title) else title
    bare = title_segments(without_version_suffix(ANNOTATION.sub("", without_features(title)).strip()))[0].strip()
    credits = (track.get("provider_data") or {}).get("artist_credits") or []
    lead = next((credit["name"] for credit in credits if credit.get("name")), None)
    lead = lead or re.split(r"\s+(?:/|&)\s+", artist, maxsplit=1)[0]
    clean_search = f"{bare} {label(lead)}".strip() if bare else ""
    queries = {}
    for value in (title_search, release_search, title, clean_search):
        if value and len(value) <= 256:
            queries.setdefault(value.casefold(), value)
    return tuple(queries.values())


def title_forms(value):
    full = without_features(value)
    forms = {title_key(full)}
    forms.update(title_key(part) for part in title_segments(full))
    base = ANNOTATION.sub("", full).strip()
    if re.search(r"[a-z\u3040-\u30ff\uac00-\ud7af]", base):
        translations = [part[1] or part[2] for part in ANNOTATION.finditer(full)
                        if HAN_TRANSLATION.fullmatch((part[1] or part[2] or "").strip()) and not versions(part[0])]
        if translations:
            forms.update([title_key(base), *(title_key(value) for value in translations)])
    return forms - {""}


def qq_titles(song):
    display = label(song.get("title") or song.get("name"))
    canonical = title_key(song.get("name"))

    def keep_annotation(part):
        caption = (part[1] or part[2] or "").strip()
        editorial = re.match(r"(?:from\s+|prod[.\s])", caption)
        return "" if editorial or HAN_TRANSLATION.fullmatch(caption) else part[0]

    without_editorial = title_key(ANNOTATION.sub(keep_annotation, display))
    # QQ's own canonical title can corroborate that an added caption is editorial.
    return title_forms(display) | {canonical} if canonical and canonical == without_editorial else title_forms(display)


def normalize_live_venue(value):
    for alias, venue in LIVE_VENUE_ALIASES:
        value = alias.sub(venue, value)
    return value


def album_key(value):
    def normalize_annotation(part):
        caption = (part[1] or part[2] or "").strip()
        return normalize_live_venue(part[0]) if LIVE_LOCATION.fullmatch(caption) else part[0]

    release = RELEASE_FORMAT.sub("", without_features(value))
    # TV shows publish the same live episode as “(第五期 Live)” and “第5期”.
    # Preserve the episode number. The recording still has to pass the live check.
    release = re.sub(r"\(?第([一二三四五六七八九十]|\d+)期(?:\s+live)?\)?$",
                     lambda m: "第" + (str("零一二三四五六七八九十".index(m[1]))
                                       if not m[1].isdigit() else m[1]) + "期", release)
    return name_key(ANNOTATION.sub(normalize_annotation, release))

def qq_album_keys(album):
    return {album_key(album.get("title")), album_key(SOUNDTRACK_CREDIT.sub("", label(album.get("name"))))}


def release_title_key(value):
    title = VOCAL_CREDIT.sub("", label(value))
    # A verified release can use a simplified Latin spelling and a separate vocalist credit.
    title = re.sub(r"([a-z])[\u0300-\u036f]+", r"\1", unicodedata.normalize("NFD", title))
    return title_key(unicodedata.normalize("NFC", title))


def live_qualifiers(*values):
    qualifiers = set()
    for value in map(label, values):
        captions = [value, *((part[1] or part[2] or "").strip() for part in ANNOTATION.finditer(value))]
        for caption in captions:
            if location := LIVE_LOCATION.fullmatch(caption):
                qualifiers.add(name_key(normalize_live_venue(location[1])))
    return qualifiers


def isrc_key(value):
    code = re.sub(r"[\s-]", "", str(value or "")).upper()
    return code if ISRC.fullmatch(code) else None


def barcode_key(value):
    code = str(value or "").strip()
    return (code.lstrip("0") or None) if BARCODE.fullmatch(code) else None


def release_matches(track, song):
    data = track.get("provider_data") or {}
    album = song.get("album") or {}
    barcode = barcode_key((data.get("identifiers") or {}).get("barcode"))
    other_barcode = barcode_key(album.get("barcode") or album.get("upc"))
    if barcode and other_barcode:
        return barcode == other_barcode
    date = str(data.get("release_date") or "")
    other_date = song.get("time_public") or album.get("time_public")
    name = album_key(track.get("album"))
    return bool(name and date == other_date and RELEASE_DATE.fullmatch(date)
                and name in qq_album_keys(album))


def artist_credit_sets(track, *, include_guests=True):
    credits = (track.get("provider_data") or {}).get("artist_credits") or []
    names = [credit["name"] for credit in credits if credit.get("name")] or (track.get("artist") or "").split(" / ")
    unknown = UNKNOWN_ARTISTS
    exact = {name_key(name) for name in names} - unknown
    guests = ({name_key(name) for name in featured_names(track.get("title"))} - unknown
              if include_guests else set())
    if len(names) == 1:
        cast = re.fullmatch(r".+\(\s*cv\s*:\s*([^()]+)\)", label(names[0]))
        if cast and name_key(cast[1]) not in unknown:
            return (exact | guests, {name_key(cast[1])} | guests)
        # A platform can retain a band as one credit or list each collaborator separately.
        parts = re.split(r"\s+&\s+", label(names[0]))
        separate = {name_key(part) for part in parts} - unknown
        if len(parts) > 1 and len(separate) == len(parts):
            # Catalogs also format three or more credits as “A, B & C”. Keep the comma-bearing
            # spelling as a candidate when it is part of an artist's actual name.
            listed = [name_key(name) for part in parts for name in re.split(r"[,、]", part)]
            if len(listed) > len(parts) and all(name not in unknown for name in listed) and len(set(listed)) == len(listed):
                return (exact | guests, separate | guests, set(listed) | guests)
            return (exact | guests, separate | guests)
    return (exact | guests,)


def profile_aliases(person):
    aliases = set()
    for field in ("basic_info", "ex_info"):
        profile = person.get(field) or {}
        for key in ("name", "alias", "foreign_name"):
            value = profile.get(key)
            if isinstance(value, str):
                aliases.add(name_key(value))
                if key != "name":
                    aliases.update(name_key(name) for name in re.split(r"[;；、|\n]+", value))
    return aliases - {""}


def localized_title_pair(first, second):
    def script(value):
        letters = "".join(char for char in value if char.isalpha())
        if letters and letters.isascii():
            return "latin"
        if re.search(r"[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]", letters):
            return "east_asian"
        return None

    return {script(first), script(second)} == {"latin", "east_asian"}


def candidate_recordings(track, songs, *, verified_album_slot=False):
    data = track.get("provider_data") or {}
    seed_isrc = isrc_key((data.get("identifiers") or {}).get("isrc"))
    duration = track.get("duration") or 0
    if not math.isfinite(duration) or duration <= 0:
        return []
    title = title_key(track.get("title"))
    titles = title_forms(track.get("title"))
    album = album_key(track.get("album"))
    release_date = str(data.get("release_date") or "")
    seed_versions = versions(track.get("title")) | versions(data.get("subtitle")) | versions(track.get("album"), release=True)
    hard_seed = seed_versions - SOFT_VERSIONS
    seed_live_qualifiers = live_qualifiers(track.get("title"), data.get("subtitle"))
    seed_live_release = live_qualifiers(track.get("album"))
    primary_artists = set().union(*artist_credit_sets(track, include_guests=False))
    guests = featured_names(track.get("title"))
    candidates = {}
    for song in songs:
        mid = song.get("mid")
        seconds = song.get("interval") or 0
        delta = abs(duration - seconds)
        if not mid or not math.isfinite(seconds) or seconds <= 0 or delta > max(6, duration * .02):
            continue
        remote_isrc = isrc_key(song.get("isrc"))
        if seed_isrc and remote_isrc and seed_isrc != remote_isrc:
            continue
        same_isrc = bool(seed_isrc and seed_isrc == remote_isrc)
        release = song.get("album") or {}
        release_name = release.get("title") or release.get("name")
        same_album = bool(album and album in qq_album_keys(release))
        remote_versions = (versions(song.get("title")) | versions(song.get("name")) | versions(song.get("subtitle"))
                           | versions(release_name, release=True) | versions(release.get("name"), release=True))
        same_release = verified_album_slot or release_matches(track, song)
        hard_remote = remote_versions - SOFT_VERSIONS
        hard_difference = hard_seed ^ hard_remote
        if hard_difference and not (same_isrc and hard_difference == {"live"}):
            continue
        remote_qualifiers = live_qualifiers(song.get("title") or song.get("name"), song.get("subtitle"))
        remote_live_release = live_qualifiers(release_name, release.get("name"))
        if ((seed_live_qualifiers and remote_qualifiers and seed_live_qualifiers != remote_qualifiers)
                or (seed_live_release and remote_live_release and seed_live_release != remote_live_release)):
            continue
        if "live" in hard_seed and not (same_isrc or same_album or same_release
                                        or seed_live_qualifiers & remote_qualifiers or seed_live_release & remote_live_release):
            continue
        credits = [person for person in song.get("singer") or [] if person.get("name")]
        remote_guests = featured_names(song.get("title") or song.get("name"))
        if guests and remote_guests and guests != remote_guests and not same_isrc:
            continue
        if guests and guests == remote_guests:
            # The same explicit guest line can carry stage roles while QQ's credits list the performers.
            credits = [person for person in credits if credit_names(person) & primary_artists]
        named = set().union(*(credit_names(person) for person in credits))
        credits.extend({"name": guest} for guest in remote_guests if name_key(guest) not in named)
        release_title = same_release and release_title_key(track.get("title")) in {
            release_title_key(song.get("title")), release_title_key(song.get("name"))
        }
        remote_titles = qq_titles(song)
        complete_title = bool(title and title in {title_key(song.get("title")), title_key(song.get("name"))})
        exact_title = bool(titles & remote_titles) or (same_release and complete_title)
        if same_album and not exact_title and delta <= 1:
            # A soundtrack credit can occupy the subtitle slot on either platform.
            source = re.sub(r'\s*\(from ["“][^"”]+["”]\)', "", without_features(track.get("title")))
            source = re.sub(r"\s*\[(english|japanese|chinese|korean)]$", r" (\1)", source.strip())
            exact_title = bool(title_key(source)) and title_key(source) == title_key(song.get("title"))
        positions = [(track.get(local) or 0, song.get(remote) or 0) for local, remote in (
            ("disc_number", "index_cd"), ("track_number", "index_album"))]
        # Character and performer sometimes share one credit on QQ. Require the
        # same album slot and a sub-second match before using just the performer.
        partial_credit = bool(same_album and exact_title and delta <= 1 and len(credits) == 1 and
                len(primary_artists) > 1 and named & primary_artists and
                positions[1][0] > 0 and positions[1][0] == positions[1][1] and
                positions[0][0] == 1 and positions[0][1] in (0, 1))
        same_position = same_release and all(local > 0 and local == remote for local, remote in positions)
        localized_title = verified_album_slot and same_position and localized_title_pair(
            title, title_key(song.get("name") or song.get("title")))
        if not (same_isrc or exact_title or title and release_title or localized_title):
            continue
        conflicting_position = same_release and any(local > 0 and remote > 0 and local != remote for local, remote in positions)
        remote_date = song.get("time_public") or release.get("time_public") or ""
        same_year = bool(RELEASE_DATE.fullmatch(release_date) and RELEASE_DATE.fullmatch(remote_date)
                         and release_date[:4] == remote_date[:4])
        candidates[mid] = LyricCandidate(mid, credits, same_album, same_isrc, same_release, same_position,
                                       partial_credit, conflicting_position, exact_title, complete_title, delta,
                                       seed_versions == remote_versions, same_year,
                                       bool(COMPILATION.search(label(release_name))), frozenset(hard_remote))
    return list(candidates.values())


def credit_names(credit):
    return {name_key(credit["name"])} | {name_key(alias) for alias in ARTIST_ALIASES.get(credit.get("mid"), ())}


def lead_artist_keys(track):
    credits = (track.get("provider_data") or {}).get("artist_credits") or []
    lead = next((credit["name"] for credit in credits if credit.get("name")), None)
    if lead:
        return {name_key(lead)} - UNKNOWN_ARTISTS
    display = (track.get("artist") or "").split(" / ")[0]
    return {name_key(display), name_key(re.split(r"\s+&\s+", display, maxsplit=1)[0])} - UNKNOWN_ARTISTS


def lead_matches(candidate, lead, aliases):
    if not candidate.credits:
        return False
    credit = candidate.credits[0]
    return bool((credit_names(credit) | aliases.get(credit.get("mid"), set())) & lead)


def matching_credits(candidates, artist_sets, aliases):
    matches = []
    for candidate in candidates:
        for artists in artist_sets:
            if not artists or len(candidate.credits) != len(artists):
                continue
            names = set()
            for credit in candidate.credits:
                name = name_key(credit["name"])
                if name in artists:
                    names.add(name)
                else:
                    identity = credit.get("mid")
                    matching_aliases = (aliases.get(identity, set()) | credit_names(credit)) & artists
                    if len(matching_aliases) == 1:
                        names.update(matching_aliases)
            if names == artists:
                matches.append(candidate)
                break
    return matches


def rank_recordings(candidates, artist_sets, aliases, lead):
    full = {c.mid for c in matching_credits(candidates, artist_sets, aliases)}
    counts = {len(artists) for artists in artist_sets if artists}
    def compatible(candidate):
        if candidate.same_isrc or candidate.same_position:
            return True
        if not candidate.exact_title or candidate.conflicting_position:
            return False
        artist = candidate.mid in full or candidate.partial_credit or (len(candidate.credits) not in counts and lead_matches(candidate, lead, aliases))
        if not artist:
            return False
        if candidate.delta <= 3:
            return True
        return candidate.same_release or candidate.same_album or (candidate.delta <= 6 and candidate.complete_title
                 and lead_matches(candidate, lead, aliases))

    return sorted((c for c in candidates if compatible(c)), key=lambda c: (
        not c.same_isrc, not c.same_position, c.delta > 3, not c.same_release, not c.same_album,
        not c.same_year, not c.same_versions, c.delta, c.compilation, c.mid))


def pick_recording(candidates, artist_sets, aliases, lead=frozenset()):
    ranked = rank_recordings(candidates, artist_sets, aliases, lead)
    proven = [candidate for candidate in ranked if candidate.same_isrc]
    if proven:
        # Each candidate here has the same recording identifier and compatible timing.
        return next((candidate.mid for candidate in proven if candidate.same_album), proven[0].mid)
    verified = [candidate.mid for candidate in ranked if candidate.same_position]
    if verified:
        return verified[0] if len(verified) == 1 else None
    close = [candidate for candidate in ranked if candidate.delta <= 3]
    matches = close or ranked
    same_release = [candidate.mid for candidate in matches if candidate.same_album]
    if len(same_release) == 1:
        return same_release[0]
    return matches[0].mid if len(matches) == 1 else None
