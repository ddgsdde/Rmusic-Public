package com.rmusic.core

import java.security.MessageDigest
import kotlin.math.roundToLong
import org.json.JSONArray
import org.json.JSONObject

fun JSONArray.objects(): List<JSONObject> = (0 until length()).mapNotNull { optJSONObject(it) }

fun JSONObject.rows(key: String = "items") = optJSONArray(key)?.objects().orEmpty()

fun JSONObject.text(key: String, fallback: String = "") =
    optString(key).takeUnless { it == "null" || it.isEmpty() } ?: fallback

fun JSONObject.child(key: String) = optJSONObject(key) ?: JSONObject()

fun json(vararg values: Pair<String, Any?>) =
    JSONObject().apply { values.forEach { (k, v) -> put(k, v ?: JSONObject.NULL) } }

fun stableHash(value: String) =
    MessageDigest.getInstance("SHA-256").digest(value.toByteArray()).joinToString("") {
        "%02x".format(it)
    }

fun pathId(value: String) = java.net.URLEncoder.encode(value, "UTF-8").replace("+", "%20")

data class CoreSession(
    val address: String,
    val token: String,
    val coreId: String,
    val userId: String,
    val username: String,
    val admin: Boolean,
    val corePublicKey: String = "",
) {
    val cacheNamespace
        get() = stableHash("$coreId\u0000$userId")
}

data class CoreIdentity(val id: String, val publicKey: String) {
    constructor(status: JSONObject) : this(status.text("core_id"), status.text("core_public_key"))
}

data class Track(val raw: JSONObject) {
    val id
        get() = raw.text("id")

    val title
        get() = raw.text("title", "未命名曲目")

    val artist
        get() = raw.text("artist", "未提供艺术家")

    val album
        get() = raw.text("album")

    val cover
        get() = raw.text("cover_url")

    val duration
        get() = raw.optDouble("duration", 0.0).coerceAtLeast(0.0)

    val data
        get() = raw.child("provider_data")

    private val verified
        get() = data.child("source_audio").takeIf { it.optBoolean("verified") } ?: JSONObject()

    val rate
        get() = verified.optInt("sample_rate").takeIf { it > 0 } ?: raw.optInt("sample_rate")

    val bits
        get() = verified.optInt("bit_depth").takeIf { it > 0 } ?: raw.optInt("bit_depth")

    val format
        get() = verified.text("format", raw.text("format")).lowercase()

    val channels
        get() = raw.optInt("channels", 2).coerceIn(1, 64)

    val lossless
        get() = format in setOf("flac", "alac", "wav", "aiff", "pcm", "dsf", "dff", "dsd")

    val dsd
        get() = format in setOf("dsf", "dff", "dsd")

    val revision
        get() =
            stableHash(
                listOf(
                        id,
                        raw.text("recording_id"),
                        data.text("source_revision"),
                        format,
                        rate,
                        bits,
                        raw.optInt("bitrate"),
                    )
                    .joinToString("\u0000")
            )

    val credits
        get() = data.rows("artist_credits")
}

/** Keep playable identity and presentation, never whole provider biographies/temporary URLs. */
fun Track.cacheMetadata(): JSONObject {
    val result = JSONObject()
    for (key in
        listOf(
            "id",
            "title",
            "artist",
            "album",
            "album_artist",
            "duration",
            "track_number",
            "disc_number",
            "source",
            "format",
            "sample_rate",
            "bit_depth",
            "channels",
            "bitrate",
            "cover_url",
            "recording_id",
            "available",
            "created_at",
        )) if (raw.has(key)) result.put(key, raw.get(key))
    val provider = JSONObject()
    for (key in
        listOf(
            "release_id",
            "artist_credits",
            "source_audio",
            "source_revision",
            "release_date",
        )) if (data.has(key)) provider.put(key, data.get(key))
    val cached = data.child("cached_from")
    if (cached.length() > 0)
        provider.put(
            "cached_from",
            json(
                "track_id" to cached.text("track_id"),
                "source" to cached.text("source"),
                "cache_id" to cached.text("cache_id"),
            ),
        )
    return result.put("provider_data", provider)
}

data class LyricWord(val millis: Long, val lengthMillis: Long, val text: String) {
    val sweepEndMillis: Long get() = millis + lengthMillis.coerceAtLeast(90)

    fun sweepProgress(positionMillis: Long): Float =
        ((positionMillis - millis).toFloat() / (sweepEndMillis - millis)).coerceIn(0f, 1f)
}
data class LyricGap(val untilMillis: Long, val outro: Boolean)
data class LyricLine(
    val millis: Long,
    val text: String,
    val translation: String = "",
    val words: List<LyricWord> = emptyList(),
    val romanization: String = "",
    val gap: LyricGap? = null,
)

object Lyrics {
    fun isUpgrade(current: JSONObject, next: JSONObject, duration: Long): Boolean {
        if (current.child("selection").text("source").isNotBlank() ||
            next.child("selection").text("source").isNotBlank()) return false
        fun quality(value: JSONObject): Int {
            val rows = document(value, duration)
            if (rows.isEmpty()) return 0
            val timing = when {
                rows.any { it.words.isNotEmpty() } -> 3
                rows.any { it.millis >= 0 } -> 2
                else -> 1
            }
            val preferred = value.text("preferred_source")
            val match = preferred.isNotBlank() && preferred == value.text("source")
            return timing * 4 + (if (match) 2 else 0) + (if (rows.any { it.translation.isNotBlank() }) 1 else 0)
        }
        return quality(next) > quality(current)
    }

    private val stamp = Regex("\\[(\\d{1,3}):(\\d{2})(?:[.:](\\d{1,3}))?]")
    private val wordStamp = Regex("<(\\d{1,3}):(\\d{2})(?:[.:](\\d{1,3}))?>")

    private fun millis(received: MatchResult): Long {
        val fraction = received.groupValues[3].padEnd(3, '0').take(3).toLong()
        return received.groupValues[1].toLong() * 60000 + received.groupValues[2].toLong() * 1000 + fraction
    }

    private val offsetTag = Regex("""\[offset:\s*([+-]?\d+)]""", RegexOption.IGNORE_CASE)
    private val metadata = Regex("""^\s*\[[A-Za-z]+:[^]]*]\s*$""")

    private fun lines(value: String, keepClears: Boolean = false): List<LyricLine> {
        val offset = offsetTag.find(value)?.groupValues?.get(1)?.toLongOrNull() ?: 0L
        val timed = value.lineSequence().flatMap { line ->
        val lineTimes = stamp.findAll(line).map(::millis).toList()
        val body = stamp.replace(line, "")
        val text = wordStamp.replace(body, "").trim()
        if (lineTimes.isEmpty() || (!keepClears && text.isEmpty())) return@flatMap emptySequence()
        val ticks = wordStamp.findAll(body).toList()
        val words = ticks.mapIndexedNotNull { index, match ->
            val next = ticks.getOrNull(index + 1)
            val word = body.substring(match.range.last + 1, next?.range?.first ?: body.length)
            val start = millis(match)
            val duration = next?.let { millis(it) - start } ?: 0L
            if (word.isEmpty() || duration < 0L) null else LyricWord(start, duration, word)
        }
        lineTimes.asSequence().map { at ->
            val delta = at - lineTimes.first()
            LyricLine((at + offset).coerceAtLeast(0), text, words = trimWords(words.map { word ->
                word.copy(millis = (word.millis + delta + offset).coerceAtLeast(0))
            }).takeIf { it.joinToString("") { word -> word.text } == text }.orEmpty())
        }
        }.sortedBy(LyricLine::millis).toList()
        if (timed.isNotEmpty()) return timed
        return value.lineSequence().map(String::trim).filter { it.isNotEmpty() && !metadata.matches(it) }
            .map { LyricLine(-1, it) }.toList()
    }

    private fun trimWords(words: List<LyricWord>): List<LyricWord> =
        words.mapIndexed { index, word ->
            val start = if (index == 0) word.text.trimStart() else word.text
            word.copy(text = if (index == words.lastIndex) start.trimEnd() else start)
        }.filter { it.text.isNotEmpty() }

    private fun supplemental(main: List<LyricLine>, translated: List<LyricLine>): Map<Int, String> {
        if (translated.isEmpty()) return emptyMap()
        if (translated.all { it.millis < 0 }) {
            if (main.size != translated.size && main.any { it.millis >= 0 }) return emptyMap()
            return translated.take(main.size).mapIndexed { i, line -> i to line.text }.toMap()
        }
        var next = 0
        return buildMap {
            for ((index, item) in main.withIndex()) {
                if (item.millis < 0) continue
                while (next < translated.size && translated[next].millis < item.millis - 350) next++
                var best = next
                while (best + 1 < translated.size &&
                    kotlin.math.abs(translated[best + 1].millis - item.millis) < kotlin.math.abs(translated[best].millis - item.millis)) best++
                val candidate = translated.getOrNull(best)
                if (candidate != null && kotlin.math.abs(candidate.millis - item.millis) <= 350) {
                    put(index, candidate.text)
                    next = best + 1
                }
            }
        }
    }

    private fun translated(main: List<LyricLine>, translation: List<LyricLine>, romanization: String): List<LyricLine> {
        val translations = supplemental(main, translation)
        val pronunciations = supplemental(main, lines(romanization))
        return main.mapIndexed { index, line ->
            line.copy(translation = translations[index].orEmpty(), romanization = pronunciations[index].orEmpty())
        }
    }

    fun parse(text: String, translation: String = ""): List<LyricLine> =
        translated(lines(text), lines(translation), "")

    fun document(value: JSONObject, trackDurationMillis: Long = 0L): List<LyricLine> {
        val primary = lines(value.text("text"))
        val timed = value.rows("word_timing").mapNotNull { row ->
            val time = row.optDouble("time")
            if (!time.isFinite() || time < 0) return@mapNotNull null
            val text = row.text("text").trim()
            var previous = time
            val words = row.rows("words").map { entry ->
                val start = entry.optDouble("time")
                val duration = entry.optDouble("duration")
                if (!start.isFinite() || start < previous || !duration.isFinite() || duration < 0) return@mapNotNull null
                previous = start
                LyricWord((start * 1000).roundToLong(), (duration * 1000).roundToLong(), entry.text("text"))
            }.let(::trimWords)
            if (text.isEmpty() || words.isEmpty() || words.joinToString("") { it.text } != text) return@mapNotNull null
            LyricLine((time * 1000).roundToLong(), text, words = words)
        }.groupBy(LyricLine::text)
        val main = if (primary.none { it.millis >= 0 } && timed.isNotEmpty()) {
            timed.values.flatten().sortedBy(LyricLine::millis)
        } else primary.map { line ->
            val match = timed[line.text]?.minByOrNull { kotlin.math.abs(it.millis - line.millis) }
            if (match != null && kotlin.math.abs(match.millis - line.millis) <= 150) line.copy(words = match.words) else line
        }
        val alternatives = value.rows("translations")
        val translation = value.text("translation").ifBlank {
            val preferred = alternatives.firstOrNull { it.text("id").startsWith("zh", ignoreCase = true) }
                ?: alternatives.firstOrNull()
            preferred?.text("text").orEmpty()
        }
        val cues = lines(translation, keepClears = true)
        val rows = translated(main, cues.filter { it.text.isNotBlank() }, value.text("romanization"))
        val clears = cues.zipWithNext().filter { (line, next) ->
            line.millis >= 0 && line.text.isNotBlank() && line.text != "//" && next.text.isEmpty()
        }.groupBy { it.first.text }
        return buildList {
            rows.forEachIndexed { index, line ->
                val last = line.words.lastOrNull()
                if (line.millis < 0 || last == null || last.lengthMillis <= 0) {
                    add(line)
                    return@forEachIndexed
                }
                val next = rows.getOrNull(index + 1)
                val boundary = next?.millis ?: trackDurationMillis
                val end = last.millis + last.lengthMillis
                // A QRC syllable can run right up to the next verse, including the entire break.
                val clear = clears[line.translation]?.firstOrNull { (cue, blank) ->
                    kotlin.math.abs(cue.millis - line.millis) <= 80 &&
                        blank.millis > last.millis && end - blank.millis >= 10_000 &&
                        kotlin.math.abs(end - boundary) <= 80
                }?.second?.millis
                if (clear == null) add(line)
                else add(line.copy(words = line.words.dropLast(1) + last.copy(lengthMillis = clear - last.millis)))
                val stop = clear ?: end
                if (boundary - stop >= 10_000) {
                    add(LyricLine(stop, "", gap = LyricGap(boundary, outro = next == null)))
                }
            }
        }
    }
}
