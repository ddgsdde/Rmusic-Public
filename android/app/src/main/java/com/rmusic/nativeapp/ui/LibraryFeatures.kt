package com.rmusic.nativeapp.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import org.json.JSONObject

internal fun focusSuffix(focus: Map<String, String>): String =
    if (focus.isEmpty()) "" else "&focus=${pathId(JSONObject(focus).toString())}"

@Composable
internal fun LibraryFocusControls(graph: AppGraph, filter: String, selected: Map<String, String>, change: (Map<String, String>) -> Unit) {
    var open by remember { mutableStateOf(false) }
    TextButton({ open = !open }) { Text(if (open) "收起 Focus" else "Focus · 曲库分面") }
    if (open) {
        val facets = rememberPage(graph, "library/facets?$filter")
        val labels = listOf("format" to "格式", "sample_rate" to "采样率", "bit_depth" to "位深",
            "year" to "发行年", "decade" to "年代", "platform" to "音源",
            "storage" to "存储状态", "genre" to "曲风", "role" to "演职员角色")
        val providers = rememberPage(graph, "plugins")
        val names = providers.value.rows().associate { it.text("id") to it.text("name") }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            val result = facets.value.child("facets")
            labels.forEach { (key,label) ->
                val options = result.rows(key)
                if (options.isNotEmpty() || key in selected) {
                    Choice(label, selected[key].orEmpty(), listOf("" to "全部") + options.map {
                        val value = it.text("value")
                        value to "${if (key == "platform") names[value] ?: value else value} · ${it.optInt("count")}"
                    }) { value -> change(if (value.isEmpty()) selected - key else selected + (key to value)) }
                }
            }
            if (selected.isNotEmpty()) TextButton({ change(emptyMap()) }) { Text("清除") }
        }
        if (facets.error.isNotBlank()) Loading(facets)
    }
}

@Composable
fun CreditsWorksPage(graph: AppGraph, a: Actions, page: Page) {
    var offset by remember { mutableIntStateOf(0) }
    var role by remember { mutableStateOf("") }
    val credits = page.kind == "credits"
    val storage = page.path.ifEmpty { "owned" }
    val data = rememberPage(graph, "library/${page.kind}?storage=$storage&limit=50&offset=$offset&credit_role=${pathId(role)}")
    LazyColumn(contentPadding = PaddingValues(22.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        item {
            PageTitle(if (credits) "演职员" else "作品")
            Loading(data)
            if (credits) {
                Choice("角色", role, listOf("" to "全部","performer" to "表演者","composer" to "作曲",
                    "lyricist" to "作词","conductor" to "指挥","producer" to "制作人","engineer" to "录音师")) {
                    role = it; offset = 0
                }
            }
        }
        items(data.value.rows(), key = { it.text("id") + ":" + it.text("role") }) { row ->
            val title = row.text(if (credits) "name" else "title")
            val id = pathId(row.text("id"))
            val path = if (credits) "library/tracks?storage=$storage&credit_id=$id&credit_role=${pathId(row.text("role"))}"
                       else "library/works/$id?storage=$storage"
            ListItem(
                headlineContent = { Text(title) },
                supportingContent = { Text("${row.text("role")} · ${row.optInt("track_count")} 首") },
                trailingContent = { TextButton({ a.nav.open(Page("tracks", row.text("id"), title, path)) }) { Text("查看曲目") } },
            )
        }
        item {
            Row {
                TextButton({ offset -= 50 }, enabled = offset > 0) { Text("上一页") }
                TextButton({ offset += 50 }, enabled = offset + 50 < data.value.optInt("total")) { Text("下一页") }
            }
        }
    }
}

@Composable
fun MergeSuggestionsPage(graph: AppGraph, a: Actions) {
    val api = graph.api.value ?: return
    val root = "library/merge-suggestions"
    var status by remember { mutableStateOf("pending") }
    var offset by remember { mutableIntStateOf(0) }
    val data = rememberPage(graph, "$root?status=$status&limit=30&offset=$offset")
    var preview by remember { mutableStateOf(JSONObject()) }
    var history by remember { mutableStateOf(JSONObject()) }
    fun decide(item: JSONObject, action: String) = a.run {
        val result = api.request("$root/${pathId(item.text("id"))}", "POST", json("action" to action, "revision" to item.optLong("revision")))
        if (action == "preview") preview = result
        else { preview = JSONObject(); history = JSONObject(); data.reload() }
    }
    LazyColumn(contentPadding = PaddingValues(22.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            PageTitle("跨源合并建议")
            Choice("状态", status, listOf("pending" to "待确认","confirmed" to "已确认","ignored" to "已忽略")) {
                status = it; offset = 0; preview = JSONObject(); history = JSONObject()
            }
            Row {
                TextButton({ a.run { api.request("$root/refresh","POST", JSONObject()); a.message = "扫描已排队" } }) { Text("扫描候选") }
                TextButton(data::reload) { Text("刷新列表") }
            }
            Loading(data)
        }
        items(data.value.rows(), key = { it.text("id") }) { row ->
            GlassPanel {
                val id = row.text("id")
                val evidence = row.child("evidence")
                Section(row.child("left").text("name") + " · " + row.child("right").text("name"))
                Text(when (evidence.text("basis")) {
                    "barcode" -> "相同发行条码 ${evidence.text("identifier")}"
                    "musicbrainz-release-group" -> "相同 MusicBrainz 发行组"
                    "single_performer_isrc" -> "${evidence.optInt("matching_recordings")} 首共同录音（ISRC）"
                    else -> "${evidence.optInt("matching_recordings")} 首录音的 ISRC、曲序和时长匹配"
                }, style = MaterialTheme.typography.bodySmall)
                Row(Modifier.horizontalScroll(rememberScrollState())) {
                    if (status == "pending") {
                        TextButton({ decide(row,"preview") }) { Text("预览") }
                        if (preview.child("suggestion").text("id") == id) {
                            TextButton({ decide(row,"confirm") }) { Text("确认合并") }
                        }
                        TextButton({ decide(row,"ignore") }) { Text("忽略") }
                    } else TextButton({ decide(row,"undo") }) { Text("撤销") }
                    TextButton({ a.run { history = api.request("$root/${pathId(id)}") } }) { Text("操作记录") }
                }
                if (preview.child("suggestion").text("id") == id) Text("将关联 ${preview.child("preview").rows("members").size} 个实体")
                if (history.child("suggestion").text("id") == id) history.rows("history").forEach { entry ->
                    Text(entry.text("action"), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        item { Row {
            TextButton({ offset -= 30 }, enabled = offset > 0) { Text("上一页") }
            TextButton({ offset += 30 }, enabled = offset + 30 < data.value.optInt("total")) { Text("下一页") }
        } }
    }
}

@Composable
fun SharedDspPage(graph: AppGraph, a: Actions) {
    val id by graph.runtime.selectedZone.collectAsStateWithLifecycle()
    val api = graph.api.value ?: return
    val root = "dsp/presets"
    val presets = rememberPage(graph, root)
    var name by remember { mutableStateOf("") }
    var selected by remember { mutableStateOf("") }
    var config by remember(id) { mutableStateOf(JSONObject()) }
    var importing by remember { mutableStateOf(false) }
    var input by remember { mutableStateOf("") }
    val items = presets.value.rows()
    val preset = items.firstOrNull { it.text("id") == selected }
    suspend fun loadZone() {
        if (id.isNotEmpty()) {
            val active = api.request("zones").rows().firstOrNull { it.text("id") == id }
            config = active?.child("dsp") ?: JSONObject()
        }
    }
    LaunchedEffect(api, id) {
        try { loadZone() }
        catch (error: kotlinx.coroutines.CancellationException) { throw error }
        catch (error: Exception) { a.message = error.message ?: "DSP 配置读取失败" }
    }
    fun save(update: Boolean) = a.run {
        val result = api.request(if (update) "$root/${pathId(selected)}" else root,
            if (update) "PUT" else "POST", json("name" to name,"config" to config))
        selected = result.text("id")
        presets.reload()
    }
    LazyColumn(contentPadding = PaddingValues(22.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            PageTitle("DSP 与预设")
            Loading(presets)
            if (id.isNotEmpty()) {
                SettingSwitch("响度均衡", "", config.optBoolean("normalize")) { enabled ->
                    config = JSONObject(config.toString()).put("enabled", true).put("normalize", enabled)
                }
                Choice("响度模式", config.text("loudness_mode","track"), listOf("track" to "单曲","album" to "专辑","smart" to "智能")) { mode ->
                    config = JSONObject(config.toString()).put("loudness_mode", mode)
                }
                Button({ a.run {
                    api.request("zones/${pathId(id)}/dsp","PUT",config)
                    a.message = "DSP 已保存"
                } }) { Text("应用当前配置") }
            } else Text("请选择播放设备后配置响度模式。")
            Choice("预设", selected, listOf("" to "选取预设") + items.map { it.text("id") to it.text("name") }) {
                selected = it
                name = items.firstOrNull { row -> row.text("id") == it }?.text("name").orEmpty()
            }
            if (preset != null) {
                TextButton({ config = JSONObject(preset.child("config").toString()) }) { Text("载入所选预设") }
                TextButton({ a.run {
                    api.request("$root/${pathId(selected)}/apply", "POST", json("zone_id" to id))
                    loadZone()
                } }, enabled = id.isNotEmpty()) { Text("应用所选到音区") }
            }
            OutlinedTextField(name, { name = it }, label = { Text("预设名称") })
            TextButton({ save(false) }, enabled = name.isNotBlank()) { Text("保存为新预设") }
            TextButton({ save(true) }, enabled = name.isNotBlank() && preset != null) { Text("更新所选预设") }
            TextButton({ importing = true }) { Text("导入 JSON") }
        }
    }
    if (importing) AlertDialog(
        onDismissRequest = { importing = false },
        title = { Text("导入 DSP 预设") },
        text = { OutlinedTextField(input, { input = it }, label = { Text("预设 JSON") }) },
        confirmButton = { TextButton({
            a.run {
                val value = JSONObject(input)
                val title = value.text("name", name)
                require(title.isNotBlank()) { "请填写预设名称" }
                val result = api.request(root,"POST",json("name" to title,"config" to (value.optJSONObject("config") ?: value)))
                selected = result.text("id"); input = ""; importing = false; presets.reload()
            }
        }) { Text("导入") } },
        dismissButton = { TextButton({ importing = false }) { Text("取消") } },
    )
}
