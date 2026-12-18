@file:OptIn(
    androidx.media3.common.util.UnstableApi::class,
    androidx.compose.material3.ExperimentalMaterial3Api::class,
)

package com.rmusic.nativeapp.ui

import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.*
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.unit.*
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import kotlinx.coroutines.*
import org.json.JSONArray
import org.json.JSONObject

@Composable
fun PlaylistsPage(graph: AppGraph, a: Actions) {
    val page = rememberPage(graph, "playlists")
    val cloud = rememberPage(graph, "playlist-directory")
    val bound = remember(page.value) {
        page.value.rows().filter { it.has("sync") }.map {
            val sync = it.child("sync")
            Triple(sync.text("provider"), sync.text("account_context"), sync.text("playlist_id"))
        }.toSet()
    }
    val cloudRows = remember(bound, cloud.value) {
        cloud.value.rows().filterNot {
            Triple(it.text("source"), it.text("account_context"), it.text("id")) in bound
        }
    }
    var filter by remember { mutableStateOf("all") }
    var smart by remember { mutableStateOf<JSONObject?>(null) }
    var conflicts by remember { mutableStateOf<JSONObject?>(null) }
    var settings by remember { mutableStateOf<JSONObject?>(null) }
    var editing by remember { mutableStateOf<JSONObject?>(null) }
    var deleting by remember { mutableStateOf<JSONObject?>(null) }
    var name by remember { mutableStateOf("") }
    var exportId by remember { mutableStateOf("") }
    var exportFormat by remember { mutableStateOf("json") }
    val export =
        rememberLauncherForActivityResult(
            ActivityResultContracts.CreateDocument("application/octet-stream")
        ) { uri ->
            if (uri != null)
                a.run {
                    val file =
                        graph.api.value!!.textFile(
                            "playlists/${pathId(exportId)}/export?format=$exportFormat"
                        )
                    withContext(Dispatchers.IO) {
                        graph.application.contentResolver.openOutputStream(uri, "w")!!.use {
                            it.write(file.toByteArray())
                        }
                    }
                    a.message = "播放列表已导出"
                }
        }
    val import =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null)
                a.run {
                    val c = graph.application.contentResolver
                    val filename =
                        c.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                            ?.use { if (it.moveToFirst()) it.getString(0) else "" }
                            .orEmpty()
                    val format = filename.substringAfterLast('.').lowercase()
                    require(format in setOf("json", "m3u", "m3u8", "csv", "pls", "xspf")) {
                        "支持 JSON、M3U、CSV、PLS、XSPF 播放列表"
                    }
                    val text =
                        withContext(Dispatchers.IO) {
                            c.openInputStream(uri)!!.use { input ->
                                val out = java.io.ByteArrayOutputStream()
                                val buf = ByteArray(16384)
                                while (true) {
                                    val n = input.read(buf)
                                    if (n < 0) break
                                    require(out.size() + n <= 2 * 1024 * 1024) { "播放列表不能超过2 MiB" }
                                    out.write(buf, 0, n)
                                }
                                out.toString("UTF-8")
                            }
                        }
                    a.importFile = format to text
                    a.nav.open(Page("import", name = filename.substringBeforeLast('.')))
                }
        }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = dockContentPadding(),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            StudioTabs(filter, listOf("all" to "全部", "personal" to "自建", "smart" to "智能规则",
                "cloud" to "跨平台云端"), change = { filter = it })
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                MobileIcon(Icons.Rounded.AutoAwesome, "创建智能歌单", soft = true) { smart = JSONObject() }

                        IconButton({ import.launch(arrayOf("*/*")) }) {
                            Icon(Icons.Rounded.FileUpload, "导入播放列表")
                        }
                        IconButton({
                            editing = JSONObject()
                            name = ""
                        }) {
                            Icon(Icons.Rounded.Add, "创建播放列表")
                        }
            }
            Loading(page)
            if (filter in setOf("all", "cloud")) Loading(cloud)
        }
        val matching = page.value.rows().filter { list -> when (filter) {
            "personal" -> !list.has("smart_query") && !list.has("sync")
            "smart" -> list.has("smart_query")
            "cloud" -> list.has("sync")
            else -> true
        } }
        items(matching, key = { it.text("id") }) { v ->
            val id = v.text("id")
            GlassPanel(
                Modifier.fillMaxWidth().clickable {
                    if (a.nav.current.id.startsWith("add:"))
                        a.run {
                            graph.api.value!!.request(
                                "playlists/${pathId(id)}/tracks",
                                "POST",
                                json("track_id" to a.nav.current.id.removePrefix("add:")),
                            )
                            a.message = "已加入播放列表"
                            a.nav.back()
                        }
                    else
                        a.nav.open(
                            Page("tracks", id, v.text("name"), "playlists/${pathId(id)}/tracks")
                        )
                }
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Artwork(graph, v.text("cover_url"), Modifier.size(64.dp), radius = 16, identity = id)
                    Column(Modifier.weight(1f).padding(start = 16.dp)) {
                        Text(v.text("name"), style = MaterialTheme.typography.titleMedium)
                        Text(
                            when {
                                v.has("smart_query") -> "智能规则"
                                v.has("sync") -> if (v.child("sync").text("mode") == "two_way") "双向同步" else "云端只读"
                                else -> "${v.optJSONArray("track_ids")?.length() ?: 0} 首"
                            },
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    MobileIcon(MobileIcons.More, "播放列表管理") { settings = v }
                }
                if (v.child("sync").text("status") == "conflict") {
                    val color = LocalMobileColors.current.warning
                    TextButton({ conflicts = v }) { Text("同步冲突 · 选择采用云端或本地", color = color) }
                }
            }
        }
        if (filter in setOf("all", "cloud") && cloudRows.isNotEmpty()) item { Section("云端播放列表") }
        items(if (filter in setOf("all", "cloud")) cloudRows else emptyList(),
            key = { listOf(it.text("source"), it.text("account_context"), it.text("id")).joinToString(":") }) { v ->
            GlassPanel {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Artwork(graph, v.text("cover_url"), Modifier.size(64.dp))
                    Column(Modifier.weight(1f).padding(start = 14.dp)) {
                        Text(
                            v.text("name", v.text("title")),
                            style = MaterialTheme.typography.titleMedium,
                        )
                        Text(v.text("source"), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                Button({
                    a.run {
                        graph.api.value!!.request(
                            "playlists/bind",
                            "POST",
                            json(
                                "provider" to v.text("source"),
                                "playlist_id" to v.text("id"),
                                "account_context" to v.text("account_context"),
                            ),
                        )
                        page.reload()
                        a.message = "已开始同步"
                    }
                }) {
                    Text("同步到曲库")
                }
            }
        }
        if (filter in setOf("all", "cloud")) item {
            TextButton({
                a.run {
                    graph.api.value!!.request("playlist-directory/refresh", "POST")
                    cloud.reload()
                }
            }) {
                Text("刷新云端目录")
            }
        }
    }
    settings?.let { list ->
        val id = list.text("id")
        val path = "playlists/${pathId(id)}"
        val sync = list.child("sync")
        val mode = sync.text("mode")
        MobileSheet("歌单设置", { settings = null }) {
            MobileRow("播放全部") {
                settings = null
                a.run { graph.runtime.playAll("$path/tracks") }
            }
            if (list.has("smart_query")) MobileRow("编辑智能规则") { settings = null; smart = list }
            else if (!id.startsWith("favorites-") && mode != "read_only") {
                MobileRow("重命名") { settings = null; name = list.text("name"); editing = list }
            }
            MobileRow("离线下载整张歌单") {
                settings = null
                a.run {
                    val api = requireNotNull(graph.api.value)
                    var offset = 0
                    do {
                        val result = api.request("$path/tracks?limit=100&offset=$offset")
                        graph.downloads.enqueueAll(result.rows().map(::Track))
                        offset += 100
                    } while (offset < result.optInt("total"))
                    a.message = "已提交到下载队列"
                }
            }
            for ((format, label) in listOf("m3u8" to "导出 M3U8", "json" to "导出 JSON")) {
                MobileRow(label) {
                    exportId = id
                    exportFormat = format
                    settings = null
                    export.launch(list.text("name") + "." + format)
                }
            }
            if (list.has("sync")) {
                for ((target, title) in listOf("read_only" to "云端只读", "two_way" to "双向同步")) {
                    if (target == mode) Text("$title · 当前", color = LocalMobileColors.current.secondary)
                    else if (target == "two_way" && sync.optJSONArray("capabilities")?.length() == 0)
                        Text("双向同步 · 平台未开放写入", color = LocalMobileColors.current.secondary)
                    else MobileRow(title) {
                        settings = null
                        a.run {
                            requireNotNull(graph.api.value).request("$path/sync", "POST", json("mode" to target))
                            page.reload()
                        }
                    }
                }
                MobileRow("刷新云端同步") {
                    settings = null
                    a.run {
                        requireNotNull(graph.api.value).request("$path/sync", "POST")
                        page.reload()
                    }
                }
                val auto = sync.optBoolean("auto_sync")
                SettingSwitch("每小时拉取", "", auto) { enabled ->
                    settings = null
                    a.run {
                        requireNotNull(graph.api.value).request("$path/sync", "POST", json("auto_sync" to enabled))
                        page.reload()
                    }
                }
            }
            if (!id.startsWith("favorites-")) MobileRow("删除播放列表") { settings = null; deleting = list }
        }
    }
    conflicts?.let { list ->
        MobileSheet("解决同步冲突", { conflicts = null }) {
            for ((choice, label) in listOf("cloud" to "采用云端", "local" to "采用本地")) {
                MobileRow(label) {
                    a.run {
                        requireNotNull(graph.api.value).request("playlists/${pathId(list.text("id"))}/sync", "POST",
                            json("resolve" to choice, "conflict_id" to list.child("sync").child("conflict").text("id")))
                        conflicts = null
                        page.reload()
                    }
                }
            }
        }
    }
    smart?.let { initial ->
        SmartPlaylistSheet(graph, a, initial, { smart = null }) { smart = null; page.reload() }
    }
    editing?.let { v ->
        AlertDialog(
            onDismissRequest = { editing = null },
            title = { Text(if (v.has("id")) "重命名播放列表" else "创建播放列表") },
            text = { OutlinedTextField(name, { name = it }, label = { Text("名称") }) },
            confirmButton = {
                TextButton(
                    {
                        a.run {
                            if (v.has("id"))
                                graph.api.value!!.request(
                                    "playlists/${pathId(v.text("id"))}",
                                    "PUT",
                                    json(
                                        "name" to name,
                                        "expected" to
                                            json(
                                                "name" to v.text("name"),
                                                "track_ids" to v.optJSONArray("track_ids"),
                                            ),
                                    ),
                                )
                            else
                                graph.api.value!!.request(
                                    "playlists",
                                    "POST",
                                    json("name" to name, "track_ids" to JSONArray()),
                                )
                            editing = null
                            page.reload()
                        }
                    },
                    enabled = name.isNotBlank(),
                ) {
                    Text("保存")
                }
            },
            dismissButton = { TextButton({ editing = null }) { Text("取消") } },
        )
    }
    deleting?.let { v ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("删除“${v.text("name")}”？") },
            text = { Text("只删除这份播放列表，不删除歌曲文件。") },
            confirmButton = {
                TextButton({
                    a.run {
                        graph.api.value!!.request("playlists/${pathId(v.text("id"))}", "DELETE")
                        deleting = null
                        page.reload()
                    }
                }) {
                    Text("删除")
                }
            },
            dismissButton = { TextButton({ deleting = null }) { Text("取消") } },
        )
    }
}

@Composable
fun PlaylistImportPage(graph: AppGraph, a: Actions) {
    val file = a.importFile
    if (file == null) {
        Column(Modifier.padding(22.dp)) {
            PageTitle("导入播放列表")
            Notice("导入内容已释放，请重新选择文件")
            TextButton({ a.nav.back() }) { Text("返回") }
        }
        return
    }
    var offset by remember { mutableIntStateOf(0) }
    var data by remember { mutableStateOf(JSONObject()) }
    var selected by remember { mutableStateOf<Map<Int, String>>(emptyMap()) }
    var error by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf(a.nav.current.name) }
    LaunchedEffect(offset) {
        busy = true
        try {
            data =
                graph.api.value!!.request(
                    "playlists/import/preview",
                    "POST",
                    json(
                        "format" to file.first,
                        "content" to file.second,
                        "offset" to offset,
                        "limit" to 50,
                    ),
                )
            data.rows().forEachIndexed { i, row ->
                if (row.text("status") == "matched")
                    selected = selected + ((offset + i) to row.child("matched").text("id"))
            }
            error = ""
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            error = e.message ?: "预览失败"
        } finally {
            busy = false
        }
    }
    DisposableEffect(Unit) { onDispose { a.importFile = null } }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(22.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            PageTitle("导入播放列表", "只导入明确匹配的曲目，不读取导入文件中的音频地址")
            OutlinedTextField(
                name,
                { name = it },
                label = { Text("播放列表名称") },
                modifier = Modifier.fillMaxWidth(),
            )
            if (busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (error.isNotBlank()) Notice(error)
            Text("已选 ${selected.size} / ${data.optInt("total")} 首")
        }
        itemsIndexed(data.rows()) { i, row ->
            val key = offset + i
            GlassPanel {
                Text(row.child("entry").text("title"))
                val choices =
                    if (row.text("status") == "matched") listOf(row.child("matched"))
                    else row.rows("candidates")
                if (choices.isEmpty()) Notice("没有明确匹配的曲目")
                choices.forEach { candidate ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        RadioButton(
                            selected[key] == candidate.text("id"),
                            { selected = selected + (key to candidate.text("id")) },
                        )
                        Text(
                            "${candidate.text("title")} · ${candidate.text("artist")}",
                            Modifier.weight(1f),
                        )
                        IconButton({ selected = selected - key }) {
                            Icon(Icons.Rounded.Close, "不导入此项")
                        }
                    }
                }
            }
        }
        item {
            Row {
                TextButton({ offset = (offset - 50).coerceAtLeast(0) }, enabled = offset > 0) {
                    Text("上一页")
                }
                TextButton({ offset += 50 }, enabled = offset + 50 < data.optInt("total")) {
                    Text("下一页")
                }
            }
            Button(
                {
                    a.run {
                        val ids = selected.toSortedMap().values.filter { it.isNotBlank() }
                        graph.api.value!!.request(
                            "playlists/import",
                            "POST",
                            json(
                                "name" to name,
                                "request_id" to java.util.UUID.randomUUID().toString(),
                                "track_ids" to JSONArray(ids),
                            ),
                        )
                        a.importFile = null
                        a.nav.root("playlists")
                        a.message = "已导入 ${ids.size} 首"
                    }
                },
                enabled = selected.isNotEmpty() && name.isNotBlank(),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text("导入已确认曲目")
            }
        }
    }
}

@Composable
private fun SmartPlaylistSheet(graph: AppGraph, a: Actions, playlist: JSONObject, close: () -> Unit, saved: () -> Unit) {
    val stored = playlist.child("smart_query")
    var name by remember { mutableStateOf(playlist.text("name")) }
    var keyword by remember { mutableStateOf(stored.text("q")) }
    var rate by remember { mutableStateOf(stored.optInt("min_sample_rate").takeIf { it > 0 }?.toString().orEmpty()) }
    var limit by remember { mutableStateOf(stored.optInt("max_results", 100).toString()) }
    var favorite by remember { mutableStateOf(stored.optBoolean("favorites_only")) }
    var preview by remember { mutableStateOf<Int?>(null) }
    fun rule() = JSONObject(stored.toString()).apply {
        if (keyword.isBlank()) remove("q") else put("q", keyword.trim())
        if (rate.isBlank()) remove("min_sample_rate") else put("min_sample_rate", rate.toInt())
        put("max_results", limit.toInt())
        put("favorites_only", favorite)
    }
    MobileSheet("智能规则", close) {
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            StudioField(name, { name = it }, "歌单名称")
            StudioField(keyword, { keyword = it; preview = null }, "曲名、艺人或专辑")
            StudioField(rate, { rate = it.filter(Char::isDigit).take(8); preview = null }, "最低采样率 · Hz")
            StudioField(limit, { limit = it.filter(Char::isDigit).take(4); preview = null }, "最多曲目")
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("仅我喜欢", Modifier.weight(1f))
                Switch(favorite, { favorite = it; preview = null })
            }
            val valid = limit.toIntOrNull() in 1..1000
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton({ a.run {
                    val result = requireNotNull(graph.api.value).request("smart-playlists/preview", "POST", json("rule" to rule()))
                    preview = result.optInt("total", result.rows().size)
                } }, enabled = valid) { Text("预览") }
                Button({ a.run {
                    val path = if (playlist.has("id")) "playlists/${pathId(playlist.text("id"))}" else "playlists"
                    val body = json("name" to name.trim(), "smart_query" to rule())
                    requireNotNull(graph.api.value).request(path, if (playlist.has("id")) "PUT" else "POST", body)
                    saved()
                } }, enabled = valid && name.isNotBlank()) { Text("保存") }
            }
            preview?.let { Text("匹配 $it 首", style = Tabular) }
        }
    }
}
