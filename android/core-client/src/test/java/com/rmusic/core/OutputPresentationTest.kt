package com.rmusic.core

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class OutputPresentationTest {
    @Test fun namesFollowCoreAliasesById() {
        val inventory = JSONObject("""{"items":[{"name":"次卧音箱","outputs":[{"id":"a","name":"次卧音响"},{"id":"b","name":"DAC"}]}]}""")
        assertEquals(mapOf("a" to "次卧音箱 · 次卧音响", "b" to "次卧音箱 · DAC"), inventory.outputLabels())
        inventory.rows().first().put("name","主卧")
        assertEquals("主卧 · DAC", inventory.outputLabels()["b"])
        assertTrue(JSONObject().outputLabels().isEmpty())
    }
    @Test fun realClockAndLevelAreIndependentOfSourceAndSlotWidth() {
        val z = json("endpoint_id" to "s3","track" to json("id" to "song"),"status" to "playing","position" to 10,"updated_at" to 100000)
        val state = json("reported_at_ms" to 99000, "output_rate_hz" to 44100,"output_bits" to 16,"slot_bits" to 32,"channels" to 2)
        val e = json("id" to "s3","kind" to "embedded","online" to true,"device_telemetry" to state)
        val path = requireNotNull(e.embeddedOutput(z,"song",100000))
        assertEquals(44100,path.optInt("sample_rate"))
        assertEquals(16,path.optInt("bit_depth"))
        assertFalse(path.has("bit_perfect_eligible"))
        assertNull(e.embeddedOutput(z,"other",100000))
        assertNull(e.embeddedOutput(z,"song",160000))
        assertNull(e.embeddedOutput(z.put("position",0),"song",100000))
        assertNull(e.embeddedOutput(z.put("status","paused"),"song",100000))
        val level = json("display_unit" to "step","step_count" to 61,"step_index" to 30,"gain_db" to -30)
        assertEquals("30 / 60 档",level.hardwareLevel())
        assertEquals("-30 dB",level.put("display_unit","db").hardwareLevel())
    }
    @Test fun matchingPcmDependsOnSourceProcessingAndFreshTelemetry() {
        val audio = json("format" to "m4a","quality" to "alac-lossless","sample_rate" to 44100,"channels" to 2,"bit_depth" to 16,"verified" to true)
        val track = Track(json("id" to "song","source" to "online","provider_data" to json("source_audio" to audio)))
        val z = json("endpoint_id" to "s3","track" to track.raw,"status" to "playing","playback_id" to "p","volume" to 0.4)
        val state = json("reported_at_ms" to 99000,"output_rate_hz" to 44100,"output_bits" to 16,"slot_bits" to 32,"channels" to 2)
        val e = json("id" to "s3","online" to true,"capabilities" to json("embedded_pcm_v1" to json()),
            "output_config" to json("volume_control" to "device"),"device_telemetry" to state)
        fun grade() = e.embeddedGrade(z,track,requireNotNull(e.embeddedOutput(z,track.id,100000)))
        assertEquals(EmbeddedGrade("无损","符合 Bit Perfect 条件"),grade())
        z.put("dsp",json("enabled" to true))
        assertEquals("强化",grade().rating)
        z.remove("dsp")
        state.put("underruns",1)
        assertEquals("待确认",grade().rating)
        state.put("underruns",0).put("channels",1)
        assertEquals("声道转换",grade().detail)
        audio.put("format","aac")
        assertEquals("有损",grade().rating)
    }
}
