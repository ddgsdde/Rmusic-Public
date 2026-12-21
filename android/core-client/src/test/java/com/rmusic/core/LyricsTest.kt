package com.rmusic.core

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class LyricsTest {
    @Test fun lateLyricsUpgradeOnlyAutomaticSelectionsAndKeepBetterTiming() {
        val plain = json("text" to "First", "source" to "local")
        val timed = json("text" to "[00:01]First", "source" to "applemusic")
        val words = JSONObject("""{"text":"[00:01]First","source":"qqmusic","word_timing":[{"time":1,"text":"First",
            "words":[{"text":"First","time":1,"duration":1}]}]}""")
        assertTrue(Lyrics.isUpgrade(plain, timed, 20000))
        assertTrue(Lyrics.isUpgrade(timed, words, 20000))
        assertFalse(Lyrics.isUpgrade(words, timed, 20000))
        assertFalse(Lyrics.isUpgrade(timed, JSONObject(), 20000))
        timed.put("selection", json("source" to "applemusic"))
        assertFalse(Lyrics.isUpgrade(timed, words, 20000))
    }

    @Test
    fun syncedClearEndsStretchedQrcBeforeTheNextVerse() {
        val doc = JSONObject("""{"translation":"[00:57.17]译文\n[00:58.86]\n[02:24.22]下一句",
            "word_timing":[{"time":57.174,"text":"甲乙丙","words":[
                {"time":57.174,"duration":0.21,"text":"甲"},{"time":57.384,"duration":0.39,"text":"乙"},
                {"time":57.774,"duration":86.446,"text":"丙"}]},
                {"time":144.22,"text":"丁","words":[{"time":144.22,"duration":1,"text":"丁"}]}]}""")
        val rows = Lyrics.document(doc)
        assertEquals(1086L, rows.first().words.last().lengthMillis)
        assertEquals(58860L, rows[1].millis)
        assertTrue(rows[1].words.isEmpty())
        assertEquals("下一句", rows[2].translation)
        assertEquals(LyricGap(144220L, false), rows[1].gap)
        assertNull(rows.last().gap)
        val outro = Lyrics.document(doc, 195250L).last()
        assertEquals(145220L, outro.millis)
        assertEquals(LyricGap(195250L, true), outro.gap)
        doc.put("translation", "[00:54.17]不同步\n[00:58.86]")
        assertEquals(86446L, Lyrics.document(doc).first().words.last().lengthMillis)
    }

    @Test
    fun enhancedLrcSweepUsesTheWordWindowAndQrcKeepsItsOwnDuration() {
        val lrc = "[00:01.00]<00:01.00>甲<00:01.51>乙<00:02.10>"
        val first = Lyrics.parse(lrc).single().words.first()
        assertEquals(510L, first.lengthMillis)
        assertEquals(.5f, first.sweepProgress(1_255), .0001f)
        assertEquals(1f, first.sweepProgress(1_510), 0f)
        val qrc = JSONObject("""{"text":"$lrc","word_timing":[{"time":1,"text":"甲乙","words":[
            {"time":1,"duration":0.32,"text":"甲"},{"time":1.51,"duration":0.4,"text":"乙"}
        ]}]}""")
        val timed = Lyrics.document(qrc).single().words.first()
        assertEquals(.5f, timed.sweepProgress(1_160), .0001f)
        assertEquals(1f, timed.sweepProgress(1_400), 0f)
    }

    @Test
    fun shortWordSweepsKeepIntermediateFramesAndOrdinaryTiming() {
        val short = LyricWord(1_000L, 0L, "字")
        assertEquals(0f, short.sweepProgress(1_000), 0f)
        assertEquals(.5f, short.sweepProgress(1_045), .0001f)
        assertEquals(1f, short.sweepProgress(short.sweepEndMillis), 0f)
        val held = LyricWord(1_000L, 300L, "歌")
        assertEquals(.6f, held.sweepProgress(1_180), .0001f)
        assertTrue(held.sweepProgress(1_299) < 1f)
        assertEquals(1f, held.sweepProgress(1_300), 0f)
    }

    @Test
    fun qqTimestampsTranslationAndMultipleTagsArePreserved() {
        val rows = Lyrics.parse("[00:12:34]第一行\n[00:14.500][00:15.500]第二行", "[00:12.340]翻译")
        assertEquals(3, rows.size)
        assertEquals(12340, rows[0].millis)
        assertEquals("翻译", rows[0].translation)
        assertEquals(15500, rows[2].millis)
    }

    @Test
    fun enhancedLrcRetainsWordWindowsAndShiftsRepeatedLines() {
        val lines = Lyrics.parse("[00:01.00][00:09.00]<00:01.00>第一<00:02.25>第二<00:03.00>")
        assertEquals(listOf(1000L, 9000L), lines.map { it.millis })
        assertEquals("第一第二", lines.first().text)
        assertEquals(listOf(LyricWord(1000L, 1250L, "第一"), LyricWord(2250L, 750L, "第二")), lines.first().words)
        assertEquals(listOf(9000L, 10250L), lines.last().words.map { it.millis })
    }

    @Test
    fun pureInstrumentalAndUntimedLyricsAreNotFabricated() {
        val untimed = Lyrics.parse("没有时间戳", "逐行翻译").single()
        assertEquals(-1L, untimed.millis)
        assertEquals("逐行翻译", untimed.translation)
        assertEquals("纯音乐", Lyrics.parse("[00:00.00]纯音乐")[0].text)
    }

    @Test
    fun qrcTextAlignsOffsetTranslationAndPlainPronunciation() {
        val document = JSONObject("""{
            "text": "[00:01.010]こんにちは\n[00:03.250]またね",
            "translations": [{"id":"ja","text":"[00:01.01]こんにちは"},{"id":"zh-Hans","text":"[00:01.20]你好\n[00:03.41]再见"}],
            "romanization":"konnichiwa\nmata ne",
            "word_timing":[{"time":1.01,"text":"こんにちは","words":[
                {"time":1.05,"duration":0.4,"text":"こん"},{"time":1.8,"duration":0.6,"text":"にちは"}
            ]},{"time":3.25,"text":"另一版本","words":[{"time":3.25,"duration":0.8,"text":"另一版本"}]}]
        }""")
        val lines = Lyrics.document(document)
        assertEquals(listOf("你好", "再见"), lines.map { it.translation })
        assertEquals(listOf("konnichiwa", "mata ne"), lines.map { it.romanization })
        assertEquals(listOf(1050L, 1800L), lines[0].words.map { it.millis })
        assertTrue(lines[1].words.isEmpty())
    }

    @Test
    fun privateAddressRecognitionDoesNotTreatPublicLookalikesAsLocal() {
        assertTrue(CoreApi.isPrivateHost("172.20.0.1"))
        assertFalse(CoreApi.isPrivateHost("172.40.0.1"))
        assertFalse(CoreApi.isPrivateHost("10.evil.example"))
    }

    @Test
    fun artworkRespectsReverseProxyPrefixWithoutDuplicatingIt() {
        val api =
            CoreApi(CoreSession("https://music.example/prefix", "", "core", "user", "qa", false))
        assertEquals(
            "https://music.example/prefix/api/v1/artwork/one",
            api.image("/api/v1/artwork/one"),
        )
        assertEquals(
            "https://music.example/prefix/api/v1/covers/two",
            api.image("/prefix/api/v1/covers/two"),
        )
        assertNull(api.image("http://untrusted.example/image"))
        api.close()
    }
}
