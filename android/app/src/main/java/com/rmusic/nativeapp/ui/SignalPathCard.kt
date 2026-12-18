package com.rmusic.nativeapp.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.layout.*
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import com.rmusic.nativeapp.playback.Playing
import org.json.JSONObject
import kotlin.math.roundToInt

@Composable
internal fun SignalPathCard(
    graph: AppGraph, song: Track?, zone: JSONObject, zones: List<JSONObject>, endpoints: Map<String, JSONObject>, local: Boolean, state: Playing,
) {
    val colors = LocalMobileColors.current
    val endpointId = zone.text("endpoint_id")
    LaunchedEffect(graph, endpointId) { graph.runtime.refreshOutputEndpoints() }
    val endpoint = endpoints[endpointId]
    val group = endpoint?.child("group")?.optJSONArray("zone_ids")
    val members = if (group == null) listOf(zone) else (0 until group.length()).mapNotNull { index ->
        zones.firstOrNull { it.text("id") == group.optString(index) }
    }
    if (song == null) {
        Notice("播放后显示实际信号路径")
        return
    }
    Text(song.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
    Spacer(Modifier.height(10.dp))
    for (member in members.ifEmpty { listOf(zone) }) {
        val memberEndpoint = endpoints[member.text("endpoint_id")]
        val localMember = local || member.text("endpoint_id") == graph.preferences.endpointId
        val remote = remoteOutputReport(member, memberEndpoint, song.id)
        val path = when {
            localMember && state.track?.id == song.id -> graph.runtime.signalPath(state)
            remote != null -> remote.path
            else -> JSONObject()
        }
        val telemetry = path.optJSONObject("device_telemetry")
        val embedded = memberEndpoint?.text("kind") == "embedded" || telemetry != null
        val source = path.child("source")
        val output = path.child("android_output")
        val rate = path.optInt("sample_rate")
        val depth = path.optInt("bit_depth")
        val mixerRate = path.optInt("mixer_sample_rate")
        val reported = rate > 0
        val exclusive = path.optBoolean("exclusive")
        val processing = path.optJSONArray("processing")?.let { array ->
            (0 until array.length()).map(array::optString).filter(String::isNotBlank)
        }.orEmpty()
        val dsp = member.child("dsp")
        val transitions = member.child("transitions")
        val activeDsp = processing.any { it.contains("DSP", ignoreCase = true) }
        val outputConfig = memberEndpoint?.child("output_config")
        val actualBuffer = output.optInt("buffer_frames")
        val configuredBuffer = outputConfig?.optInt("buffer_ms") ?: 0
        val sourceFormat = source.text("format", song.format).lowercase()
        val sourceRate = source.optInt("sample_rate").takeIf { it > 0 } ?: song.rate
        val sourceBits = source.optInt("bit_depth").takeIf { it > 0 } ?: song.bits
        val lossy = sourceFormat in setOf("aac", "mp3", "opus", "vorbis", "wma_lossy") ||
            processing.any { it.contains("有损") || it.contains("lossy", ignoreCase = true) }
        val converted = activeDsp || mixerRate > 0 && mixerRate != rate ||
            sourceRate > 0 && rate != sourceRate || sourceBits > 0 && depth in 1 until sourceBits
        val bluetooth = output.optBoolean("bluetooth")
        val bridgeGrade = telemetry?.let { memberEndpoint?.embeddedGrade(member, song, path) }
        val grade = when {
            remote?.previous == true && !localMember -> "上次输出"
            !reported -> "准备中"
            bridgeGrade != null -> bridgeGrade.rating
            lossy -> "有损"
            bluetooth -> if (song.lossless) "无损音源" else "蓝牙输出"
            converted -> "强化"
            song.lossless || path.optBoolean("bit_perfect_eligible") -> "无损"
            else -> "格式待确认"
        }
        val stream = path.child("transport_format")
        val volume = memberEndpoint?.child("device_volume")
        val extra = if (telemetry == null) emptyList() else buildList {
            if (outputConfig?.text("volume_control") == "device")
                volume?.hardwareLevel()?.let { add("设备音量" to if (volume.optBoolean("muted")) "静音 · $it" else it) }
            val details = listOfNotNull(channels(path.optInt("channels")).ifBlank { null },
                telemetry.optInt("slot_bits").takeIf { it > 0 }?.let { "$it bit 时隙" })
            if (details.isNotEmpty()) add("通道" to details.joinToString(" · "))
        }
        val steps = listOf(
            "音源" to signalFormat(sourceFormat, sourceRate, sourceBits),
            "传输" to listOf(path.text("transport").substringBefore(" · 本机缓存"),
                signalFormat("", stream.optInt("sample_rate"), stream.optInt("bit_depth")))
                .filter(String::isNotBlank).distinct().joinToString(" · "),
            "解码" to path.text("decoder").replace(Regex("([0-9]+) Hz")) {
                signalFormat("", it.groupValues[1].toIntOrNull() ?: 0, 0)
            },
            "处理" to processing.filterNot { it.startsWith("Android共享输出") }.joinToString(" · "),
            "输出" to listOf(path.text("output"), signalFormat("",rate,depth)).filter(String::isNotBlank).joinToString(" · "),
            "混音" to signalFormat("", mixerRate, path.optInt("mixer_bit_depth")),
        ).filter { it.second.isNotBlank() } + extra
        var details by remember(member.text("id"), song.id) { mutableStateOf(false) }
        val rows = if (!details) emptyList() else listOf(
            "DSP 声学状态" to buildList {
                add(when {
                    activeDsp -> "已应用 DSP"
                    dsp.optBoolean("enabled") -> "已配置 DSP · 等待实际报告"
                    else -> "未启用 DSP"
                })
                if (dsp.optBoolean("enabled") && dsp.optBoolean("normalize"))
                    add("响度均衡 · 目标 ${dsp.optDouble("target_lufs", -18.0)} LUFS")
                if (transitions.optInt("fade_in_ms") > 0) add("淡入 ${transitions.optInt("fade_in_ms")} ms")
                if (transitions.optInt("fade_out_ms") > 0) add("淡出 ${transitions.optInt("fade_out_ms")} ms")
            }.joinToString("\n"),
            "输出端" to listOf(path.text("output", memberEndpoint?.text("name").orEmpty())
                    .ifBlank { member.text("name", "等待实际输出") },
                if (reported) listOf(signalFormat(path.text("sample_type").replace('_', ' '), rate, depth), channels(path.optInt("channels")))
                    .filter(String::isNotBlank).joinToString(" · ") else "",
                if (mixerRate > 0) "混音器 · ${signalFormat("", mixerRate, 0)}" else output.text("mixer_note")
            ).filter(String::isNotBlank).joinToString("\n"),
            "缓冲与音量" to buildList {
                if (telemetry?.has("buffer_ms") == true) add("实际缓冲 ${telemetry.optInt("buffer_ms")} ms")
                else if (actualBuffer > 0 && rate > 0) add("实际缓冲 ${(actualBuffer * 1000.0 / rate).roundToInt()} ms")
                else if (configuredBuffer > 0) add("配置缓冲 ${configuredBuffer} ms")
                else add("缓冲未报告")
                if (telemetry?.has("wifi_rssi_dbm") == true) add("Wi-Fi ${telemetry.optInt("wifi_rssi_dbm")} dBm")
                if (telemetry?.has("underruns") == true) add("设备报告欠载 ${telemetry.optInt("underruns")} 次")
                val deviceVolume = volume
                add(when {
                    outputConfig?.text("volume_control") == "device" && deviceVolume?.optBoolean("muted") == true -> "已静音"
                    outputConfig?.text("volume_control") == "device" && deviceVolume?.hardwareLevel() != null -> "设备音量 ${deviceVolume.hardwareLevel()}"
                    outputConfig?.text("volume_control") != "device" && member.optBoolean("muted") -> "已静音"
                    outputConfig?.text("volume_control") == "fixed" -> "固定输出"
                    localMember -> "本机音量 ${(graph.devices.volume() * 100).roundToInt()}%"
                    outputConfig?.text("volume_control") == "device" && deviceVolume?.has("value") == true ->
                        "设备音量 ${(deviceVolume.optDouble("value", 1.0) * 100).roundToInt()}%"
                    member.has("volume") -> "音区音量 ${(member.optDouble("volume", 1.0) * 100).roundToInt()}%"
                    else -> "音量未报告"
                })
            }.joinToString(" · "),
        )
        if (group != null) {
            Text(member.text("name", "同步输出"), style = MaterialTheme.typography.labelLarge, color = colors.secondary,
                modifier = Modifier.padding(top = 7.dp, bottom = 7.dp))
        }
        Column(Modifier.fillMaxWidth().clip(GlassShape).background(colors.subtle).padding(horizontal = 14.dp)) {
            Row(Modifier.fillMaxWidth().padding(vertical = 11.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween) {
                val tint = when (grade) {
                    "无损" -> colors.success
                    "有损" -> colors.warning
                    else -> colors.accent
                }
                Text(grade, Modifier.clip(PillShape).background(tint.copy(alpha=.12f)).padding(horizontal=9.dp, vertical=4.dp),
                    color=tint, style=MaterialTheme.typography.labelLarge)
                Text(when {
                    embedded && !reported -> "等待设备上报"
                    bridgeGrade != null -> bridgeGrade.detail
                    bluetooth -> "蓝牙编码未确认"
                    path.optBoolean("bit_perfect_eligible") && !lossy && !converted -> "符合 Bit Perfect 条件"
                    activeDsp -> "DSP 已处理"
                    exclusive -> "独占输出"
                    else -> "系统共享输出"
                }, style=MaterialTheme.typography.labelMedium, color=colors.secondary)
            }
            for ((label, value) in steps) {
                Row(Modifier.fillMaxWidth().padding(vertical=6.dp), horizontalArrangement=Arrangement.spacedBy(9.dp)) {
                    Box(Modifier.padding(top=5.dp).size(7.dp).background(colors.accent, CircleShape))
                    Text(label, style=MaterialTheme.typography.labelMedium, color=colors.secondary)
                    Text(value, Modifier.weight(1f), style=Tabular.merge(MaterialTheme.typography.bodySmall))
                }
            }
            Text(if (details) "收起参数" else "详细参数", Modifier.fillMaxWidth().clickable { details = !details }.padding(vertical=11.dp),
                color=colors.accent, style=MaterialTheme.typography.labelMedium)
            for ((label, value) in rows) {
                HorizontalDivider(color = colors.line)
                Row(Modifier.fillMaxWidth().padding(vertical = 11.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(label, Modifier.width(88.dp), style = MaterialTheme.typography.labelMedium, color = colors.secondary)
                    Text(value, Modifier.weight(1f), style = Tabular.merge(MaterialTheme.typography.bodySmall), color = colors.text)
                }
            }
        }
    }
}

internal data class RemoteOutputReport(val path: JSONObject, val previous: Boolean) {
    fun formatLabel(track: Track): String {
        if (path.has("device_telemetry")) return signalFormat("", path.optInt("sample_rate"), path.optInt("bit_depth"))
        val format = playbackResolution(path, track)
        return if (previous && format.isNotBlank()) "上次 · $format" else format
    }
}

private val reportedTransportFormat = Regex("^(?:Remote FLAC transport|Core (?:FLAC transport|PCM conversion)): (\\d+) Hz / (\\d+) bit")

internal fun playbackResolution(path: JSONObject, track: Track): String {
    val outputRate = path.optInt("sample_rate")
    if (outputRate <= 0) return ""
    val source = path.child("source")
    val sourceRate = source.optInt("sample_rate").takeIf { it > 0 } ?: track.rate
    val sourceBits = source.optInt("bit_depth").takeIf { it > 0 } ?: track.bits
    if (path.text("sample_type") in setOf("dsd_native", "dsd_dop")) {
        val rate = if (path.text("sample_type") == "dsd_dop") outputRate * 16 else outputRate
        return signalFormat("DSD", listOf(sourceRate, rate).filter { it > 0 }.minOrNull() ?: 0, 1)
    }
    val transport = path.child("transport_format")
    val rates = mutableListOf(outputRate, path.optInt("mixer_sample_rate"), transport.optInt("sample_rate"))
    val depths = mutableListOf(path.optInt("bit_depth"), path.optInt("mixer_bit_depth"), transport.optInt("bit_depth"))
    if (!track.dsd && source.text("format").lowercase() !in setOf("dsf", "dff", "dsd")) {
        rates.add(sourceRate)
        depths.add(sourceBits)
    }
    path.optJSONArray("processing")?.let { stages ->
        for (index in 0 until stages.length()) reportedTransportFormat.find(stages.optString(index))?.destructured?.let { (rate, bits) ->
            rate.toIntOrNull()?.let(rates::add)
            bits.toIntOrNull()?.let(depths::add)
        }
    }
    return signalFormat("", rates.filter { it > 0 }.minOrNull() ?: 0, depths.filter { it > 0 }.minOrNull() ?: 0)
}

internal fun remoteOutputReport(zone: JSONObject, endpoint: JSONObject?, trackId: String): RemoteOutputReport? {
    if (endpoint == null) return null
    val playback = endpoint.child("playback")
    if (endpoint.text("kind") == "embedded" || endpoint.child("capabilities").has("embedded_pcm_v1")) {
        val current = zone.text("playback_id").isNotBlank() && zone.text("playback_id") == playback.text("core_playback_id") &&
            playback.text("track_id") == trackId && playback.child("signal_path").optInt("sample_rate") > 0
        if (!current) return endpoint.embeddedOutput(zone, trackId)?.let { RemoteOutputReport(it, false) }
    }
    if (trackId.isBlank() || playback.text("track_id") != trackId) return null
    val path = playback.optJSONObject("signal_path") ?: return null
    val instance = zone.text("playback_id")
    if (instance.isNotBlank() && instance == playback.text("core_playback_id")) return RemoteOutputReport(path, false)
    return path.takeIf { it.optInt("sample_rate") > 0 }?.let { RemoteOutputReport(it, true) }
}

private fun channels(count: Int) = when (count) {
    0 -> ""
    1 -> "单声道"
    2 -> "立体声"
    else -> "$count 声道"
}

internal fun signalFormat(format: String, rate: Int, depth: Int) = buildList {
    if (format.isNotBlank() && format != "unknown") add(format.uppercase())
    if (rate > 0) {
        val factor = if (rate >= 1_000_000) 1_000_000 else 1_000
        val value = if (rate % factor == 0) (rate / factor).toString()
            else (rate.toDouble() / factor).toString()
        add("$value ${if (factor == 1_000_000) "MHz" else "kHz"}")
    }
    if (depth > 0) add("$depth bit")
}.joinToString(" · ")
