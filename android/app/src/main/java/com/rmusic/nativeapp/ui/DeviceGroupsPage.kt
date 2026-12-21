@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay

@Composable
internal fun DeviceGroupsPage(graph: AppGraph, a: Actions) {
    val groups = groupLevelsPage(graph)
    val endpoints = rememberPage(graph, "endpoints")
    val zones by graph.runtime.zones.collectAsStateWithLifecycle()
    var editing by remember { mutableStateOf<JSONObject?>(null) }
    var removing by remember { mutableStateOf<JSONObject?>(null) }
    var levels by remember { mutableStateOf<JSONObject?>(null) }
    val capable = endpoints.value.rows().filter { endpoint ->
        val agreement = endpoint.child("bridge_protocol")
        endpoint.optBoolean("online") && agreement.optInt("major") == 1 &&
            agreement.optBoolean("negotiated") && agreement.text("transport") in setOf("media_pull", "pcm_pull") &&
            agreement.optBoolean("group")
    }.map { it.text("id") }.toSet()
    val eligible = zones.filter { it.text("endpoint_id") in capable }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)) {
        item {
            Loading(groups)
            Button({ editing = JSONObject() }) { Text("组合设备") }
            endpoints.value.rows().forEach { endpoint ->
                val agreement = endpoint.child("bridge_protocol")
                if (endpoint.optBoolean("online") && agreement.text("transport") == "pcm_pull" && !agreement.optBoolean("group"))
                    Notice("${endpoint.text("name")} 当前仅支持单独播放，需升级支持组合同步的固件。")
            }
            if (!groups.busy && groups.value.rows().isEmpty()) Notice("当前没有设备组合")
        }
        items(groups.value.rows(), key = { it.text("id") }) { g ->
            GlassPanel {
                Text(g.text("name"), style = MaterialTheme.typography.titleLarge)
                g.rows("members").forEach { member ->
                    Text("${member.text("name")} · ${if (member.optBoolean("online")) "在线" else "离线"} · 网络往返 ${member.rttText()}")
                }
                if (g.text("error").isNotBlank()) Notice(g.text("error"))
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    TextButton({ graph.runtime.selectZone(g.text("zone_id")); a.message = "已选择${g.text("name")}" }) { Text("在这里听") }
                    TextButton({ levels = g }) { Text("音量与延迟") }
                    TextButton({ editing = g }) { Text("调整成员") }
                    TextButton({ removing = g }) { Text("拆开") }
                }
            }
        }
    }
    editing?.let { g ->
        val initial = g.optJSONArray("zone_ids")?.let { a -> (0 until a.length()).map { a.optString(it) }.toSet() }.orEmpty()
        var name by remember(g) { mutableStateOf(g.text("name")) }
        var picked by remember(g) { mutableStateOf(initial) }
        val options = (eligible + g.rows("members").map {
            json("id" to it.text("zone_id"), "name" to it.text("name"))
        }).distinctBy { it.text("id") }
        MobileSheet(if (g.has("id")) "调整成员" else "组合设备", { editing = null }) {
            StudioField(name, { name = it }, "设备组合名称")
            for (zone in options) {
                val id = zone.text("id")
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(zone.playbackName(graph), Modifier.weight(1f))
                    Checkbox(id in picked, { if (it) picked = picked + id else picked = picked - id })
                }
            }
            if (options.size < 2) Notice("至少需要两台支持同步输出的设备")
            Button({ a.run {
                val body = json("name" to name.trim(), "zone_ids" to JSONArray(picked.toList()))
                if (g.has("id")) {
                    body.put("expected_revision", g.optLong("revision"))
                    requireNotNull(graph.api.value).request("device-groups/${pathId(g.text("id"))}", "PUT", body)
                } else {
                    body.put("request_id", UUID.randomUUID().toString())
                    body.put("source_zone_id", graph.runtime.selectedZone.value.takeIf { it in picked } ?: picked.first())
                    requireNotNull(graph.api.value).request("device-groups", "POST", body)
                }
                editing = null
                groups.reload()
            } }, enabled = picked.size >= 2 && name.isNotBlank()) { Text("保存组合") }
        }
    }
    levels?.let { selected ->
        MobileSheet("独立音量与延迟", { levels = null }) {
            groups.value.rows().find { it.text("id")==selected.text("id") }?.let {
                MemberLevels(graph, a, it)
            }
        }
    }
    removing?.let { g ->
        AlertDialog({ removing = null }, title = { Text("拆开「${g.text("name")}」？") },
            confirmButton = { TextButton({ a.run {
                requireNotNull(graph.api.value).request("device-groups/${pathId(g.text("id"))}", "DELETE")
                removing = null
                groups.reload()
            } }) { Text("拆开") } },
            dismissButton = { TextButton({ removing = null }) { Text("取消") } })
    }
}

private fun JSONObject.rttText() = if (isNull("network_rtt_ms")) "—" else "${optDouble("network_rtt_ms")} ms"

@Composable
internal fun groupLevelsPage(graph: AppGraph): PageData {
    val data = rememberPage(graph, "device-groups")
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner, data) {
        owner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                delay(10_000)
                if (!data.busy) data.reload()
            }
        }
    }
    return data
}

@Composable
internal fun MemberLevels(graph: AppGraph, a: Actions, g: JSONObject) {
    Text("负值提前，正值延后。下次起播生效。", style = MaterialTheme.typography.bodySmall)
            g.rows("members").forEach { member ->
                val id = member.text("zone_id")
                key(id) {
                    var state by remember(member) { mutableStateOf(member) }
                    var draft by remember { mutableStateOf<Float?>(null) }
                    val active = state.optBoolean("online")
                    val mode = state.text("volume_control")
                    val label = when {
                        !active -> "离线"
                        mode == "device" -> "硬件音量"
                        mode == "fixed" -> "固定音量"
                        else -> "软件音量"
                    }
                    val enabled = active && state.optBoolean("volume_supported", true)
                    val value = draft ?: state.optDouble("volume", 0.0).toFloat().coerceIn(0f, 1f)
                    val level = if (!enabled) "—" else
                        state.optJSONObject("device_volume")?.takeIf { draft == null }?.hardwareLevel()
                            ?: "${(value * 100 + 0.5f).toInt()}%"
                    val path = "device-groups/${pathId(g.text("id"))}/members/${pathId(id)}/volume"
                    Text("${member.text("name")} · $label · $level")
                    Slider(value, { draft = it.coerceAtMost(state.optDouble("volume_max", 1.0).toFloat()) },
                        enabled = enabled, modifier = Modifier.dragOnlyVolume(), onValueChangeFinished = { a.run {
                            try {
                                state = requireNotNull(graph.api.value).request(path, "PATCH", json("volume" to value.toDouble()))
                            } finally { draft = null }
                        } })
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("静音", Modifier.weight(1f))
                        Switch(state.optBoolean("muted"), { next -> a.run {
                            state = requireNotNull(graph.api.value).request(path, "PATCH", json("muted" to next))
                        } }, enabled = active && state.optBoolean("mute_supported", true))
                    }

                    if (state.has("delay_ms")) {
                        var edit by remember { mutableStateOf<String?>(null) }
                        val stored = state.optInt("delay_ms")
                        val valueMs = edit?.toIntOrNull()
                        Text("网络往返 ${state.rttText()}", style = MaterialTheme.typography.bodySmall)
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            OutlinedTextField(value = edit ?: stored.toString(),
                                onValueChange = { if (it.matches(Regex("-?[0-9]{0,3}"))) edit = it },
                                modifier = Modifier.weight(1f), singleLine = true, label = { Text("延迟校正 (ms)") })
                            TextButton({ edit = "0" }) { Text("归零") }
                            TextButton({ a.run {
                                state = requireNotNull(graph.api.value).request(path.removeSuffix("volume")+"delay", "PATCH", json("delay_ms" to requireNotNull(valueMs)))
                                edit = null
                            } }, enabled = valueMs != null && valueMs in -500..500 && valueMs != stored) { Text("保存") }
                        }
                    }
                    HorizontalDivider()
                }
            }
}
