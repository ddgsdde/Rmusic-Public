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

@Composable
internal fun DeviceGroupsPage(graph: AppGraph, a: Actions) {
    val groups = rememberPage(graph, "device-groups")
    val endpoints = rememberPage(graph, "endpoints")
    val zones by graph.runtime.zones.collectAsStateWithLifecycle()
    var editing by remember { mutableStateOf<JSONObject?>(null) }
    var removing by remember { mutableStateOf<JSONObject?>(null) }
    var levels by remember { mutableStateOf<JSONObject?>(null) }
    val capable = endpoints.value.rows().filter { it.optBoolean("online") &&
        it.text("kind") in setOf("coreaudio", "wasapi", "asio", "alsa") &&
        it.child("capabilities").optBoolean("group_output_v2") }.map { it.text("id") }.toSet()
    val eligible = zones.filter { it.text("endpoint_id") in capable }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp)) {
        item {
            Loading(groups)
            Button({ editing = JSONObject() }) { Text("组合设备") }
            if (!groups.busy && groups.value.rows().isEmpty()) Notice("当前没有设备组合")
        }
        items(groups.value.rows(), key = { it.text("id") }) { g ->
            GlassPanel {
                Text(g.text("name"), style = MaterialTheme.typography.titleLarge)
                g.rows("members").forEach { member ->
                    Text("${member.text("name")} · ${if (member.optBoolean("online")) "在线" else "离线"}")
                }
                if (g.text("error").isNotBlank()) Notice(g.text("error"))
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    TextButton({ graph.runtime.selectZone(g.text("zone_id")); a.message = "已选择${g.text("name")}" }) { Text("在这里听") }
                    TextButton({ levels = g }) { Text("音量") }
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
    levels?.let { g ->
        MobileSheet("独立音量", { levels = null }) {
            g.rows("members").forEach { member ->
                val id = member.text("zone_id")
                key(id) {
                    var volume by remember { mutableFloatStateOf(member.optDouble("volume", 1.0).toFloat().coerceIn(0f, 1f)) }
                    var muted by remember { mutableStateOf(member.optBoolean("muted")) }
                    Text("${member.text("name")} · ${(volume * 100).toInt()}%")
                    Slider(volume, { volume = it }, modifier = Modifier.dragOnlyVolume(), onValueChangeFinished = { a.run {
                        requireNotNull(graph.api.value).request("device-groups/${pathId(g.text("id"))}/members/${pathId(id)}/volume",
                            "PATCH", json("volume" to volume.toDouble()))
                    } })
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("静音", Modifier.weight(1f))
                        Switch(muted, { next -> a.run {
                            requireNotNull(graph.api.value).request("device-groups/${pathId(g.text("id"))}/members/${pathId(id)}/volume",
                                "PATCH", json("muted" to next))
                            muted = next
                        } })
                    }
                }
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
