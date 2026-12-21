package com.rmusic.nativeapp.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import com.rmusic.core.child
import com.rmusic.core.rows
import com.rmusic.core.hardwareLevel
import com.rmusic.core.text
import com.rmusic.nativeapp.AppGraph
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt

internal fun Modifier.dragOnlyVolume() = pointerInput(Unit) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        var dragged = false
        do {
            val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id }
                ?: break
            if (abs(change.position.x - down.position.x) > viewConfiguration.touchSlop) dragged = true
            // Block the Slider's tap-to-seek gesture while leaving horizontal drags and accessibility actions intact.
            if (!change.pressed && !dragged) change.consume()
        } while (change.pressed)
    }
}

@Composable
internal fun OutputVolumeSlider(graph: AppGraph, a: Actions, zone: JSONObject, endpoint: JSONObject?) {
    val id = zone.text("id")
    if (zone.text("endpoint_id").startsWith("group-") || id.startsWith("group-zone-")) {
        val groups = groupLevelsPage(graph)
        val group = groups.value.rows().find { it.text("zone_id") == id }
        if (group != null) MemberLevels(graph, a, group) else Loading(groups)
        return
    }
    val offline = id == "offline"
    val mode = endpoint?.child("output_config")?.text("volume_control")
    val hardware = endpoint?.child("device_volume")
    val localPlayer = if (offline) graph.runtime.player else null
    val label = when (mode) {
        "device" -> "设备音量"
        "fixed" -> "固定音量"
        else -> "软件音量"
    }
    val reported = when {
        localPlayer != null -> localPlayer.volume
        mode == "device" -> hardware?.optDouble("value", 1.0)?.toFloat() ?: 1f
        mode == "fixed" -> 1f
        else -> zone.optDouble("volume", 1.0).toFloat()
    }.coerceIn(0f, 1f)
    val enabled = if (offline) localPlayer != null else endpoint?.optBoolean("online") == true &&
        mode != "fixed" && (mode != "device" || hardware?.optBoolean("supported") == true)
    var draft by remember(id) { mutableStateOf<Float?>(null) }
    var saving by remember(id) { mutableStateOf(false) }
    val displayed = draft ?: reported
    val level = if (mode == "device" && draft == null) hardware?.hardwareLevel() else null
    Text(if (enabled) "$label " + (level ?: "${(displayed * 100).roundToInt()}%") else when {
        mode == "fixed" -> label
        endpoint?.optBoolean("online") != true && !offline -> "设备离线"
        else -> "此输出无法调节音量"
    })
    Slider(displayed, { draft = it }, enabled = enabled && !saving,
        modifier = Modifier.dragOnlyVolume().semantics { contentDescription = label },
        onValueChangeFinished = {
            draft?.let { level ->
                saving = true
                a.run {
                    try { graph.runtime.setOutputVolume(id, level.toDouble()) }
                    finally { draft = null; saving = false }
                }
            }
        })
}
