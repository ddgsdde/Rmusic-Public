@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package com.rmusic.nativeapp.ui

import android.graphics.BitmapFactory
import android.util.Base64
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Search
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

private fun JSONObject.supports(capability: String): Boolean =
    optJSONArray("capabilities")?.let { values ->
        (0 until values.length()).any { values.optString(it) == capability }
    } == true

internal fun JSONObject.connectedMusicSources(): List<JSONObject> =
    rows().filter { it.optBoolean("enabled") && it.optBoolean("authenticated") && it.supports("search") }

@Composable
fun ProviderSettingsPage(graph: AppGraph, a: Actions) {
    val plugins = rememberPage(graph, "plugins")
    LazyColumn(contentPadding = PaddingValues(22.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { PageTitle("音乐平台"); Loading(plugins) }
        items(plugins.value.rows().filter { it.text("kind") != "extension" }, key = { it.text("id") }) { plugin ->
            ProviderSettingsCard(graph, a, plugin, plugins::reload)
        }
    }
}

@Composable
private fun ProviderSettingsCard(graph: AppGraph, a: Actions, plugin: JSONObject, refresh: () -> Unit) {
    val api = graph.api.value ?: return
    val id = pathId(plugin.text("id"))
    val enabled = plugin.optBoolean("enabled")
    val qualityOptions = plugin.rows("quality_options")
    var form by remember { mutableStateOf<JSONObject?>(null) }
    var login by remember { mutableStateOf<JSONObject?>(null) }
    var revision by remember { mutableIntStateOf(0) }
    var health by remember { mutableStateOf(JSONObject()) }
    var quality by remember { mutableStateOf("") }
    LaunchedEffect(api, id, enabled, revision) {
        if (enabled && api.session.admin) {
            try {
                health = api.request("plugins/$id/health")
                if (qualityOptions.isNotEmpty()) quality = api.request("providers/$id/quality").text("quality")
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                a.message = error.message ?: "平台无法连接"
            }
        }
    }
    GlassPanel {
        Section(plugin.text("name", plugin.text("id")))
        if (api.session.admin) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(if (enabled) "已启用" else "已停用", Modifier.weight(1f))
                Switch(enabled, { value ->
                    a.run {
                        api.request("plugins/$id", "PATCH", json("enabled" to value))
                        refresh()
                    }
                })
            }
            if (enabled) {
                if (qualityOptions.isNotEmpty() && quality.isNotEmpty()) {
                    Choice("在线音质", quality, qualityOptions.map { it.text("id") to it.text("label") }) { value ->
                        a.run {
                            api.request("providers/$id/quality", "PATCH", json("quality" to value))
                            quality = value
                        }
                    }
                }
                Text(if (health.optBoolean("authenticated")) "已连接" else "未连接")
                val modes = plugin.rows("authentication").ifEmpty {
                    val old = plugin.optJSONArray("login_types") ?: JSONArray()
                    (0 until old.length()).map { index ->
                        val type = old.getString(index)
                        json("id" to type, "mode" to "qr_login", "label" to plugin.child("login_labels").text(type, type))
                    }
                }
                modes.forEach { mode ->
                    OutlinedButton({ form = mode }) { Text(mode.text("label", mode.text("id"))) }
                }
                if (plugin.supports("logout") && health.optBoolean("authenticated")) {
                    TextButton({
                        a.run {
                            api.request("providers/$id/logout", "POST", JSONObject())
                            revision++
                            refresh()
                        }
                    }) { Text("退出平台账号") }
                }
                if (plugin.supports("sync") && health.optBoolean("authenticated")) {
                    TextButton({ a.run {
                        api.request("providers/$id/sync", "POST", JSONObject())
                        a.message = "平台歌单已同步"
                    } }) { Text("同步平台歌单") }
                }
            }
        }
    }
    form?.let { mode ->
        ProviderCredentialDialog(mode, close = { form = null }) { credentials ->
            form = null
            a.run {
                val reply = api.request("providers/$id/login", "POST", json("type" to mode.text("id"), "credentials" to credentials))
                if (reply.text("status") == "authenticated") {
                    a.message = "平台已连接"
                    revision++
                    refresh()
                } else login = reply
            }
        }
    }
    login?.let {
        ProviderLoginProgress(api, id, it) {
            login = null
            revision++
            refresh()
        }
    }
}

@Composable
private fun ProviderCredentialDialog(option: JSONObject, close: () -> Unit, submit: (JSONObject) -> Unit) {
    val fields = option.rows("fields")
    val values = remember(option) { mutableStateMapOf<String, String>() }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(option.text("label", "连接平台")) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                fields.forEach { field ->
                    val id = field.text("id")
                    OutlinedTextField(
                        value = values[id].orEmpty(), onValueChange = { values[id] = it }, singleLine = true,
                        label = { Text(field.text("label", id)) },
                        visualTransformation = if (field.text("kind") == "secret") PasswordVisualTransformation()
                                               else VisualTransformation.None,
                    )
                }
            }
        },
        confirmButton = {
            TextButton({ submit(JSONObject(values.toMap())) },
                enabled = fields.all { !it.optBoolean("required", true) || !values[it.text("id")].isNullOrBlank() }) { Text("继续") }
        },
        dismissButton = { TextButton(close) { Text("取消") } },
    )
}

@Composable
private fun ProviderLoginProgress(api: CoreApi, provider: String, initial: JSONObject, close: () -> Unit) {
    var value by remember(initial) { mutableStateOf(initial) }
    var error by remember(initial) { mutableStateOf("") }
    var code by remember(initial) { mutableStateOf("") }
    var submitting by remember(initial) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val session = initial.text("session_id")
    val needsCode = value.text("status") == "verification_required"
    fun submit(answer: String) {
        if (submitting || session.isBlank()) return
        submitting = true
        code = ""
        error = ""
        scope.launch {
            try {
                value = api.request("providers/$provider/login/${pathId(session)}", "POST", json("code" to answer))
                if (value.text("status") == "cancelled") close()
            } catch (exception: CancellationException) {
                throw exception
            } catch (exception: Exception) {
                error = exception.message ?: "验证码提交失败"
            } finally {
                submitting = false
            }
        }
    }
    val terminal = setOf("authenticated","success","done","logged_in","expired","error","refused","timeout","cancelled")
    LaunchedEffect(api, initial) {
        val id = initial.text("session_id")
        if (id.isBlank() || needsCode) return@LaunchedEffect
        while (value.text("status") !in terminal) {
            delay(2000)
            try {
                value = api.request("providers/$provider/login/${pathId(id)}")
            } catch (exception: CancellationException) {
                throw exception
            } catch (exception: Exception) {
                error = exception.message ?: "授权状态读取失败"
                break
            }
        }
    }
    val qr = value.text("qr_data_url", initial.text("qr_data_url"))
    val bitmap = remember(qr) {
        if (qr.startsWith("data:image/") && qr.length < 1_048_576) runCatching {
            val bytes = Base64.decode(qr.substringAfter(','), Base64.DEFAULT)
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            if (bounds.outWidth !in 1..1024 || bounds.outHeight !in 1..1024) null
            else BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
        }.getOrNull() else null
    }
    val launch = LocalUriHandler.current
    AlertDialog(
        onDismissRequest = { if (needsCode) submit("") else close() },
        title = { Text(initial.child("login_copy").text("title", "连接平台")) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                val status = value.text("status")
                val url = initial.text("authorization_url")
                if (status !in terminal && url.startsWith("https://")) {
                    Button({ launch.openUri(url) }) { Text("在浏览器授权") }
                }
                if (status !in terminal && bitmap != null) {
                    Image(bitmap, initial.child("login_copy").text("qrLabel", "登录二维码"), Modifier.size(210.dp))
                }
                val message = when (status) {
                    "authenticated", "success", "done", "logged_in" -> "平台已连接"
                    "scanned" -> initial.child("login_copy").text("scanned", "请在平台确认登录")
                    "verification_required" -> value.text("error", "输入受信任设备收到的六位验证码")
                    in terminal -> value.text("error", "授权已结束，可关闭后重试")
                    else -> initial.child("login_copy").text("scan", "等待授权")
                }
                Text(error.ifBlank { message })
                if (needsCode) {
                    OutlinedTextField(
                        value = code, onValueChange = { code = it.filter { digit -> digit in '0'..'9' }.take(6) },
                        label = { Text("验证码") }, enabled = !submitting, singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.NumberPassword),
                    )
                }
            }
        },
        confirmButton = {
            if (needsCode) {
                TextButton({ submit(code) }, enabled = code.length == 6 && !submitting) { Text("验证并连接") }
            } else TextButton(close) { Text("关闭") }
        },
        dismissButton = {
            if (needsCode) TextButton({ submit("") }, enabled = !submitting) { Text("取消") }
        },
    )
}

@Composable
fun OnlineMediaPage(graph: AppGraph, a: Actions) {
    val plugins = rememberPage(graph, "plugins")
    val sources = remember(plugins.value) { plugins.value.connectedMusicSources() }
    var selection by rememberSaveable { mutableStateOf("") }
    val source = sources.firstOrNull { it.text("id") == selection } ?: sources.firstOrNull()
    Column(Modifier.fillMaxSize()) {
        Box(Modifier.padding(horizontal = 20.dp)) { Loading(plugins) }
        if (source == null) {
            if (!plugins.busy) Column(Modifier.padding(horizontal = 20.dp)) {
                Notice("尚未连接可浏览的在线音源")
                if (graph.api.value?.session?.admin == true)
                    TextButton({ a.nav.open(Page("providers")) }) { Text("管理音源") }
            }
        } else {
            StudioTabs(source.text("id"), sources.map { it.text("id") to it.text("name") },
                change = { selection = it }, modifier = Modifier.padding(horizontal = 20.dp))
            ProviderMediaPage(graph, a, source)
        }
    }
}

@Composable
internal fun ProviderMediaPage(graph: AppGraph, a: Actions, source: JSONObject) {
    val id = source.text("id")
    key(id, source.text("version"), source.text("account_context")) {
        val options = buildList {
            if (source.supports("recommendations")) add("recommendations" to "平台推荐")
            if (source.supports("playlists") && source.supports("playlist_tracks")) add("playlists" to "平台歌单")
            if (source.supports("browse_tracks_v1")) add("browse" to "在线浏览")
            add("search" to "在线搜索")
        }
        var tab by rememberSaveable { mutableStateOf(options.first().first) }
        var page by rememberSaveable { mutableIntStateOf(1) }
        var listId by rememberSaveable { mutableStateOf("") }
        var listTitle by rememberSaveable { mutableStateOf("") }
        var collection by rememberSaveable { mutableStateOf("created") }
        val current = tab.takeIf { active -> options.any { it.first == active } } ?: options.first().first
        val root = "providers/${pathId(id)}"
        BackHandler(listId.isNotBlank()) { listId = ""; page = 1 }

        Column(Modifier.fillMaxSize()) {
            if (listId.isNotBlank()) {
                TextButton({ listId = ""; page = 1 }, modifier = Modifier.padding(horizontal = 20.dp)) {
                    Text("返回歌单")
                }
            } else {
                StudioTabs(current, options, change = { next ->
                    if (next == "search") a.nav.open(Page("search", path = id))
                    else if (next != tab) {
                        tab = next
                        page = 1
                    }
                }, modifier = Modifier.padding(horizontal = 20.dp))
            }
            if (current == "search" && listId.isBlank()) {
                Box(Modifier.padding(20.dp)) {
                    PillAction("搜索${source.text("name")}", Icons.Rounded.Search) {
                        a.nav.open(Page("search", path = id))
                    }
                }
                return@Column
            }
            val path = when {
                listId.isNotBlank() -> "$root/playlists/${pathId(listId)}/tracks?page=$page"
                current == "playlists" -> "$root/playlists?collection=$collection&page=$page"
                else -> "$root/$current?page=$page"
            }
            val recommendations = listId.isBlank() && current == "recommendations"
            val snapshot = recommendations && source.supports("recommendation_snapshot_v1")
            val cachePath = "$path#${source.text("version")}:${source.text("account_context")}"
            val data = if (snapshot) rememberPage(graph, "$path&cached=true", revalidate = "$path&refresh=true", cachePath = cachePath)
                else rememberPage(graph, path, cachePath = cachePath)
            val sections = remember(data.value, recommendations, current, listId) {
                when {
                    recommendations -> data.value.rows("sections").map { row ->
                        OnlineSection(row.text("id"), row.text("title"), row.rows(), row.rows("playlists"))
                    }.filter { it.tracks.isNotEmpty() || it.playlists.isNotEmpty() }
                    listId.isBlank() && current == "playlists" ->
                        listOf(OnlineSection(current, playlists = data.value.rows()))
                    else -> listOf(OnlineSection(current, tracks = data.value.rows()))
                }
            }
            key(path) {
                OnlineTracks(graph, a, sections,
                    openPlaylist = { playlist ->
                        listId = playlist.text("id")
                        listTitle = playlist.text("name")
                        page = 1
                    },
                    header = {
                        item {
                            if (listId.isNotBlank()) Section(listTitle)
                            if (listId.isBlank() && current == "playlists") {
                                StudioTabs(collection, listOf("created" to "创建的歌单", "collected" to "收藏的歌单"), change = {
                                    collection = it
                                    page = 1
                                })
                            }
                            Loading(data)
                            data.value.text("notice").takeIf(String::isNotBlank)?.let { Notice(it) }
                            if (!data.busy && data.error.isBlank() && sections.none { it.tracks.isNotEmpty() || it.playlists.isNotEmpty() })
                                Notice("这个栏目暂时没有内容")
                        }
                    },
                    footer = {
                        val next = data.value.optInt("next_page")
                        if (page > 1 || next > page) item {
                            Row {
                                TextButton({ page-- }, enabled = page > 1) { Text("上一页") }
                                TextButton({ page = next }, enabled = next > page) { Text("下一页") }
                            }
                        }
                    })
            }
        }
    }
}

private data class OnlineSection(
    val id: String,
    val title: String = "",
    val tracks: List<JSONObject> = emptyList(),
    val playlists: List<JSONObject> = emptyList(),
)

@Composable
private fun OnlineTracks(
    graph: AppGraph, a: Actions, sections: List<OnlineSection>,
    openPlaylist: (JSONObject) -> Unit, header: LazyListScope.() -> Unit, footer: LazyListScope.() -> Unit,
) {
    val api = graph.api.value ?: return
    val ids = remember(sections) { sections.flatMap { section -> section.tracks.map { it.text("id") } }.distinct().take(200) }
    var states by remember(ids) { mutableStateOf(JSONObject()) }
    var revision by remember(ids) { mutableIntStateOf(0) }
    LaunchedEffect(api, ids, revision) {
        if (ids.isNotEmpty()) {
            try {
                states = api.request("library/availability", "POST", json("track_ids" to JSONArray(ids))).child("items")
            } catch (error: CancellationException) {
                throw error
            } catch (_: Exception) { states = JSONObject() }
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = dockContentPadding()) {
        header()
        sections.forEach { section ->
            if (section.title.isNotBlank()) item(key = "section:${section.id}") {
                Box(Modifier.padding(top = 14.dp, bottom = 8.dp)) { Section(section.title) }
            }
            if (section.playlists.isNotEmpty()) item(key = "playlists:${section.id}") {
                LazyRow(Modifier.padding(bottom = 10.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(section.playlists, key = { it.text("id") }) { playlist ->
                        Column(Modifier.width(142.dp).clickable { openPlaylist(playlist) },
                            verticalArrangement = Arrangement.spacedBy(5.dp)) {
                            Artwork(graph, playlist.text("cover_url"), Modifier.size(142.dp), radius = 16,
                                identity = playlist.text("id"))
                            Text(playlist.text("name"), style = MaterialTheme.typography.titleMedium,
                                maxLines = 2, overflow = TextOverflow.Ellipsis)
                            if (playlist.has("track_count") && playlist.optBoolean("track_count_known", true))
                                SmallCaption("${playlist.optInt("track_count")} 首")
                        }
                    }
                }
            }
            val rows = section.tracks
            itemsIndexed(rows, key = { index, row -> "${section.id}:$index:${row.text("id")}" }) { index, row ->
                val track = Track(row)
                val status = states.text(track.id)
                TrackRow(graph, track, a, { a.play(rows, index) },
                    cacheInLibrary = if (status == "online" && api.session.admin) ({
                        a.run {
                            val path = "library/tracks/${pathId(track.id)}/cache"
                            api.request(path, "POST", JSONObject())
                            a.message = "缓存任务已排队"
                            repeat(15) {
                                delay(2000)
                                val state = api.request(path).text("status")
                                if (state in setOf("ready","failed","unable","paused","cancelled")) {
                                    revision++
                                    return@run
                                }
                            }
                            revision++
                        }
                    }) else null)
                when (status) {
                    "local" -> SmallCaption("已在本地曲库")
                    "cache" -> SmallCaption("已缓存")
                    "online" -> SmallCaption("仅在线")
                }
            }
        }
        footer()
    }
}
