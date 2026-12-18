package com.rmusic.core

import org.json.JSONObject

/** Device and output aliases are Core inventory properties. Zone names stay independent. */
fun JSONObject.outputLabels(): Map<String, String> = buildMap {
    for (device in rows()) {
        for (output in device.rows("outputs")) {
            val id = output.text("id")
            val label = listOf(device.text("name"), output.text("name")).filter(String::isNotBlank).joinToString(" · ")
            if (id.isNotBlank() && label.isNotBlank()) put(id, label)
        }
    }
}

fun JSONObject.hardwareLevel(): String? {
    val gain = optDouble("gain_db")
    if (text("display_unit") == "db" && gain.isFinite()) return "${gain.toString().removeSuffix(".0")} dB"
    val count = optInt("step_count")
    val index = optInt("step_index", -1)
    return if (count >= 2 && index in 0 until count) "$index / ${count - 1} 档" else null
}

/** Independent device telemetry has neither track nor playback IDs. Only show live readings. */
fun JSONObject.embeddedOutput(zone: JSONObject, trackId: String, nowMs: Long = System.currentTimeMillis()): JSONObject? {
    val pcm = child("capabilities").optJSONObject("embedded_pcm_v1") != null
    if ((!pcm && text("kind") != "embedded") || !optBoolean("online") || text("id") != zone.text("endpoint_id") ||
        zone.text("status") != "playing" || trackId.isBlank() || zone.child("track").text("id") != trackId) return null
    val state = child("device_telemetry")
    val stamp = state.optLong("reported_at_ms")
    val rate = state.optInt("output_rate_hz")
    if (nowMs - stamp !in -5000L..45000L || rate !in 8000..768000 ||
        stamp < zone.optLong("updated_at") - zone.optDouble("position", 0.0) * 1000) return null
    return json("sample_rate" to rate, "bit_depth" to state.optInt("output_bits").takeIf { it in 1..32 },
        "channels" to state.optInt("channels"), "output" to state.text("model", text("name")),
        "device_telemetry" to state).apply {
        if (pcm) put("decoder", "Core PCM 解码").put("transport", "HTTP PCM")
    }
}

data class EmbeddedGrade(val rating: String, val detail: String)

// Eligibility describes the configured PCM chain. Do not set the driver verification flag.
fun JSONObject.embeddedGrade(zone: JSONObject, track: Track, path: JSONObject): EmbeddedGrade {
    val state = path.child("device_telemetry")
    val observed = track.data.child("source_audio")
    val verified = observed.optBoolean("verified")
    val quality = if (verified) observed.text("quality").lowercase() else ""
    val hz = path.optInt("sample_rate")
    val bits = path.optInt("bit_depth")
    val input = observed.optInt("channels").takeIf { verified && it > 0 } ?: track.raw.optInt("channels")
    val output = path.optInt("channels")
    val mode = child("output_config").text("volume_control")
    val fades = zone.child("transitions")
    val lossy = track.format in setOf("aac","mp3","ogg","opus","vorbis","wma_lossy") ||
        "aac" in quality || track.format == "m4a" && verified && track.bits == 0
    if (lossy) return EmbeddedGrade("有损", "有损音源")
    val changes = buildList {
        if (zone.child("dsp").optBoolean("enabled")) add("DSP")
        if (fades.optInt("fade_in_ms") > 0 || fades.optInt("fade_out_ms") > 0) add("淡入淡出")
        if (mode == "software" && (zone.optBoolean("muted") || zone.optDouble("volume") != 1.0)) add("软件音量")
        if (mode == "device" && child("device_volume").optBoolean("muted")) add("静音")
        if (track.rate > 0 && hz > 0 && track.rate != hz) add("重采样")
        if (track.bits > 0 && bits > 0 && track.bits != bits) add("位深转换")
        if (input > 0 && output > 0 && input != output) add("声道转换")
    }
    if (changes.isNotEmpty()) return EmbeddedGrade("强化", changes.joinToString(" · "))
    val lossless = track.format in setOf("flac","alac","wav","aif","aiff","pcm") ||
        track.format == "m4a" && "alac" in quality
    val reason = when {
        state.optInt("underruns") > 0 -> "设备报告欠载"
        !lossless || !verified && track.raw.text("source") != "local" -> "等待无损音源确认"
        track.rate <= 0 || hz <= 0 || track.bits <= 0 || bits <= 0 || input <= 0 || output <= 0 -> "缺少采样率、位深或声道信息"
        child("capabilities").optJSONObject("embedded_pcm_v1") == null || zone.text("playback_id").isEmpty() ||
            mode !in setOf("fixed","device","software") -> "等待播放链路信息"
        else -> return EmbeddedGrade("无损", "符合 Bit Perfect 条件")
    }
    return EmbeddedGrade("待确认", reason)
}
