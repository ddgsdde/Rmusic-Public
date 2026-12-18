package com.rmusic.nativeapp.ui

import android.text.format.Formatter
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import org.json.JSONArray
import org.json.JSONObject

private val reviewFilters = listOf("incomplete" to "资料不全", "missing_cover" to "缺封面",
    "unmatched" to "未匹配", "conflict" to "资料冲突", "all" to "全部曲目")
private val reviewFields = listOf("title" to "歌名", "artist" to "艺人", "album" to "专辑",
    "album_artist" to "专辑艺人", "disc_number" to "碟号", "track_number" to "曲号",
    "start_track_number" to "连续曲号起点")

@Composable
internal fun LibraryCuratePage(graph: AppGraph, a: Actions) {
    var filter by remember { mutableStateOf(reviewFilters.first()) }
    var offset by remember { mutableIntStateOf(0) }
    var filterOpen by remember { mutableStateOf(false) }
    var selection by remember { mutableStateOf(listOf<String>()) }
    var preview by remember { mutableStateOf<JSONObject?>(null) }
    var writing by remember { mutableStateOf<JSONObject?>(null) }
    val fields = remember { mutableStateMapOf<String, String>() }
    var busy by remember { mutableStateOf(false) }
    val resource = rememberPage(graph, "library/metadata/review?filter=${filter.first}&offset=$offset")

    fun page(next: Int) {
        selection = emptyList()
        preview = null
        offset = next
    }
    fun submit(previewOnly: Boolean) {
        val values = JSONObject()
        for ((key, value) in fields) {
            if (value.isBlank() || key == "start_track_number") continue
            if (key.endsWith("_number")) values.put(key, value.toIntOrNull() ?: 0)
            else values.put(key, value.trim())
        }
        val body = json("ids" to JSONArray(selection), "fields" to values, "preview" to previewOnly)
        fields["start_track_number"]?.takeIf { it.isNotBlank() }?.let {
            body.put("start_track_number", it.toIntOrNull() ?: 0)
        }
        a.run {
            busy = true
            try {
                val reply = requireNotNull(graph.api.value).request("library/metadata/review","POST",body)
                if (previewOnly) preview = reply else {
                    a.message = "已保存 ${reply.rows().size} 首曲目的资料"
                    fields.clear()
                    page(0)
                    resource.reload()
                }
            } finally { busy = false }
        }
    }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = dockContentPadding(),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Loading(resource)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box {
                    OutlinedButton({ filterOpen = true }, enabled = !busy) { Text(filter.second) }
                    DropdownMenu(filterOpen, { filterOpen = false }) {
                        reviewFilters.forEach { option ->
                            DropdownMenuItem(text = { Text(option.second) }, onClick = {
                                filterOpen = false
                                filter = option
                                page(0)
                            })
                        }
                    }
                }
                TextButton({
                    selection = if (selection.size == resource.value.rows().size) emptyList()
                        else resource.value.rows().map { it.text("id") }
                    preview = null
                }, enabled = !busy && resource.value.rows().isNotEmpty()) {
                    Text(if (selection.isNotEmpty() && selection.size == resource.value.rows().size) "取消全选" else "全选本页")
                }
            }
        }
        if (selection.isNotEmpty()) item {
            GlassPanel {
                Section("校对 ${selection.size} 首曲目")
                Text("留空会保留原值，连续曲号按勾选顺序填写。")
                reviewFields.forEach { (key, label) ->
                    OutlinedTextField(fields[key].orEmpty(), { fields[key] = it; preview = null },
                        Modifier.fillMaxWidth(), singleLine = true, enabled = !busy, label = { Text(label) },
                        keyboardOptions = KeyboardOptions(keyboardType =
                            if (key.endsWith("_number")) KeyboardType.Number else KeyboardType.Text))
                }
                Button({ submit(true) }, enabled = !busy && fields.values.any { it.isNotBlank() }) { Text("预览校对") }
            }
        }
        items(resource.value.rows(), key = { it.text("id") }) { track ->
            val id = track.text("id")
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Checkbox(id in selection, { checked ->
                    selection = if (checked) selection + id else selection - id
                    preview = null
                }, enabled = !busy)
                Column(Modifier.weight(1f)) {
                    Text(track.text("title"), style = MaterialTheme.typography.titleSmall)
                    Text("${track.text("artist")} · ${track.text("album")}", style = MaterialTheme.typography.bodySmall)
                }
                if (track.text("format").lowercase() in setOf("flac","mp3","m4a","mp4","alac")) {
                    TextButton({ writing = track }, enabled = !busy) { Text("写回标签") }
                }
            }
        }
        item {
            val total = resource.value.optInt("total")
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton({ page(offset - 50) }, enabled = !busy && offset > 0) { Text("上一页") }
                Text("$total 首")
                TextButton({ page(offset + 50) }, enabled = !busy && offset + 50 < total) { Text("下一页") }
            }
        }
    }
    preview?.let { result ->
        AlertDialog(onDismissRequest = { if (!busy) preview = null }, title = { Text("校对预览") },
            text = {
                LazyColumn(Modifier.heightIn(max = 420.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(result.rows(), key = { it.text("id") }) { change ->
                        Text("${reviewSummary(change.child("before"))} → ${reviewSummary(change.child("after"))}")
                    }
                }
            },
            confirmButton = { TextButton({ submit(false) }, enabled = !busy) { Text("应用到 Core 曲库") } },
            dismissButton = { TextButton({ preview = null }, enabled = !busy) { Text("取消") } })
    }
    writing?.let { track ->
        AlertDialog(onDismissRequest = { writing = null }, title = { Text("写回音频标签") },
            text = { Text("将《${track.text("title")}》在 Core 的资料、封面与可用歌词写入音频文件。") },
            confirmButton = { TextButton({
                writing = null
                a.run {
                    requireNotNull(graph.api.value).request("library/tracks/${pathId(track.text("id"))}/tags/write","POST")
                    a.message = "写回已加入后台任务，可在日志中查看"
                }
            }) { Text("写回文件") } },
            dismissButton = { TextButton({ writing = null }) { Text("取消") } })
    }
}
private fun reviewSummary(row: JSONObject): String =
    "${row.text("title")} · ${row.text("artist")} · ${row.text("album")} · ${row.text("album_artist")} · 碟 ${row.optInt("disc_number")} / 曲 ${row.optInt("track_number")}"

@Composable
internal fun OrphanArtworkControl(graph: AppGraph, a: Actions, onClean: () -> Unit) {
    var result by remember { mutableStateOf<JSONObject?>(null) }
    var busy by remember { mutableStateOf(false) }
    TextButton({ a.run {
        busy = true
        try { result = requireNotNull(graph.api.value).request("artwork-cache/orphans") }
        finally { busy = false }
    } }, enabled = !busy) { Text("预览可清理图片") }
    result?.let { data ->
        val rows = data.rows()
        AlertDialog(onDismissRequest = { if (!busy) result = null }, title = { Text("孤立图片清理") },
            text = {
                if (rows.isEmpty()) Text("没有可清理的孤立图片")
                else Column {
                    Text("可清理 ${rows.size} 张已替换图片 · " +
                        Formatter.formatShortFileSize(graph.application, data.optLong("bytes")))
                    LazyColumn(Modifier.heightIn(max = 240.dp)) {
                        items(rows, key = { it.text("id") }) { row ->
                            Text(row.text("id").take(12) + " · " + Formatter.formatShortFileSize(graph.application, row.optLong("bytes")))
                        }
                    }
                }
            }, confirmButton = {
                TextButton({
                    if (rows.isEmpty()) result = null else a.run {
                        busy = true
                        try {
                            val reply = requireNotNull(graph.api.value).request("artwork-cache/orphans","POST",
                                json("ids" to JSONArray(rows.map { it.text("id") })))
                            a.message = "已清理 ${reply.optInt("removed")} 张，跳过 ${reply.optInt("skipped")} 张，失败 ${reply.optInt("failed")} 张"
                            result = null
                            onClean()
                        } finally { busy = false }
                    }
                }, enabled = !busy) { Text(if (rows.isEmpty()) "关闭" else "确认清理") }
            }, dismissButton = {
                if (rows.isNotEmpty()) TextButton({ result = null }, enabled = !busy) { Text("取消") }
            })
    }
}
