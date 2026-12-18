@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp.ui

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.QueueMusic
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import org.json.JSONObject
import java.util.Locale
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive

@Composable
internal fun ProfilePage(graph: AppGraph, a: Actions) {
    val api by graph.api.collectAsStateWithLifecycle()
    val error by graph.connectionError.collectAsStateWithLifecycle()
    val c = LocalMobileColors.current
    val user = api?.session?.username.orEmpty()
    var speed by remember { mutableStateOf("") }
    var testing by remember { mutableStateOf(false) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = dockContentPadding(), verticalArrangement = Arrangement.spacedBy(24.dp)) {
        item {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Box(Modifier.size(54.dp).background(c.accentSoft, CircleShape), contentAlignment = Alignment.Center) {
                    Text(user.firstOrNull()?.uppercase() ?: "R", style = display(24, 29), color = c.accent)
                }
                Column {
                    Text(user, style = display(26, 32))
                    Text(if (api?.session?.admin == true) "管理员" else "音乐账户", color = c.secondary,
                        style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        item {
            GlassPanel {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    CoreGlyph(Modifier.size(30.dp))
                    Column(Modifier.weight(1f).clickable { a.nav.open(Page("core")) }) {
                        Text("Core", style = MaterialTheme.typography.titleLarge)
                        Text(if (error.isBlank()) api?.session?.address.orEmpty() else "连接中断",
                            style = MaterialTheme.typography.bodySmall, color = if (error.isBlank()) c.success else c.warning)
                    }
                    OutlinedButton({
                        testing = true
                        a.run {
                            try {
                                val (latency, rate) = requireNotNull(api).measureConnection()
                                speed = String.format(Locale.ROOT, "%d ms · %.1f Mbps", latency, rate)
                            } finally { testing = false }
                        }
                    }, enabled = !testing) { Text(if (testing) "测速中" else speed.ifBlank { "链路测速" }) }
                }
            }
        }
        item {
            Section("音乐")
            ProfileGroup(a, listOf(
                Triple("favorites", "我喜欢", Icons.Rounded.FavoriteBorder),
                Triple("downloads", "本机离线音乐", Icons.Rounded.Download),
                Triple("playlists", "歌单", Icons.AutoMirrored.Rounded.QueueMusic),
                Triple("stats", "聆听统计与历史", Icons.Rounded.BarChart),
            ))
        }
        item {
            Section("设置")
            ProfileGroup(a, listOf(
                Triple("devices", "播放设备与同步组", Icons.Rounded.Speaker),
                Triple("dsp", "DSP 声学", Icons.Rounded.Equalizer),
                Triple("quality", "音质与音频缓存", Icons.Rounded.HighQuality),
                Triple("appearance", "外观", Icons.Rounded.Contrast),
                Triple("output", "本机输出与 USB DAC", Icons.Rounded.Headphones),
                Triple("settings", "全部设置", Icons.Rounded.Settings),
            ))
        }
    }
}

@Composable
internal fun SettingsLinks(a: Actions) {
    val admin = a.graph.api.value?.session?.admin == true
    val sources = Triple("providers", if (admin) "音源与插件" else "可用音源", Icons.Rounded.Extension)
    val access = Triple("account", if (admin) "连接与访问" else "账号与安全", Icons.Rounded.Security)
    ProfileGroup(a, if (admin) listOf(
        sources,
        Triple("core-library", "曲库与资料", Icons.Rounded.LibraryMusic),
        Triple("core-storage", "音频存储", Icons.Rounded.Storage),
        access,
        Triple("maintenance", "系统与恢复", Icons.Rounded.PendingActions),
    ) else listOf(sources, access))
}

@Composable
private fun ProfileGroup(actions: Actions, links: List<Triple<String, String, ImageVector>>) {
    GlassPanel {
        links.forEachIndexed { index, (route, title, icon) ->
            if (index != 0) HorizontalDivider(color = LocalMobileColors.current.line)
            MobileRow(title, icon = icon) { actions.nav.open(Page(route)) }
        }
    }
}

@Composable
internal fun AppearancePage(theme: String, reduced: Boolean, onTheme: (String) -> Unit, onMotion: (Boolean) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(20.dp), verticalArrangement = Arrangement.spacedBy(24.dp)) {
        GlassPanel {
            Text("主题模式", style = MaterialTheme.typography.titleMedium)
            listOf("system" to "跟随系统", "light" to "浅色 · Silk Alabaster", "dark" to "深色 · Obsidian Vinyl")
                .forEach { (key, label) ->
                    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clickable { onTheme(key) },
                        verticalAlignment = Alignment.CenterVertically) {
                        Text(label, Modifier.weight(1f))
                        RadioButton(theme == key, onClick = { onTheme(key) })
                    }
                }
        }
        GlassPanel {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("动效减弱", style = MaterialTheme.typography.titleMedium)
                    Text("减少页面转场及播放器动画", color = LocalMobileColors.current.secondary)
                }
                Switch(reduced, onMotion)
            }
        }
    }
}

@Composable
internal fun CoreToolsPage(graph: AppGraph, a: Actions, kind: String) {
    val path = when (kind) {
        "account" -> "auth/me"
        "guests" -> "auth/external-accounts"
        "jobs" -> "jobs?limit=30"
        "core-library" -> "library/roots"
        else -> "maintenance/health"
    }
    val page = rememberPage(graph, path)
    val playbackZones by graph.runtime.zones.collectAsStateWithLifecycle()
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(kind, page, lifecycle) {
        if (kind == "jobs") lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (isActive) {
                delay(5000)
                page.reload()
            }
        }
    }
    var archive by remember { mutableStateOf<JSONObject?>(null) }
    var maintenanceNotice by remember { mutableStateOf("") }
    var guest by remember { mutableStateOf<JSONObject?>(null) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { Loading(page) }
        if (kind == "jobs") {
            val preparations = if (page.value.has("playback_preparations")) page.value.rows("playback_preparations")
                else playbackZones.mapNotNull { zone ->
                    zone.optJSONObject("preparing")?.let {
                        json("zone_id" to zone.text("id"), "zone_name" to zone.text("name"), "download" to it)
                    }
                }
            items(preparations, key = { "preparation:" + it.text("zone_id") }) { item ->
                val download = item.child("download")
                val done = download.optLong("downloaded_bytes")
                val total = download.optLong("total_bytes")
                GlassPanel {
                    Text("正在完整下载 · ${item.text("zone_name")}", style = MaterialTheme.typography.labelMedium)
                    Text(download.text("title"), style = MaterialTheme.typography.titleMedium)
                    if (total > 0) LinearProgressIndicator(progress = { (done.toDouble() / total).toFloat().coerceIn(0f, 1f) })
                    val downloaded = android.text.format.Formatter.formatShortFileSize(graph.application, done)
                    val expected = if (total > 0) " / " + android.text.format.Formatter.formatShortFileSize(graph.application, total) else ""
                    Text(downloaded + expected, style = Tabular)
                }
            }
        }
        if (kind == "guests" && page.error.isBlank()) item {
            Button({ guest = JSONObject() }) { Text("添加外部访客") }
        }
        if (kind == "account") item {
            GlassPanel {
                Text(page.value.text("username"), style = display(24, 29))
                AccountSecurity(graph, a, page)
                MobileRow("Core 连接与测速") { a.nav.open(Page("core")) }
                if (graph.api.value?.session?.admin == true) {
                    MobileRow("外部访客") { a.nav.open(Page("guests")) }
                }
                TextButton({ graph.logout() }) { Text("退出登录") }
            }
        } else if (kind == "maintenance") item {
            GlassPanel {
                val storage = page.value.child("storage")
                if (storage.has("available_bytes"))
                    Text("可用空间 ${storage.optLong("available_bytes") / (1024 * 1024)} MiB")
                val backups = rememberPage(graph, "maintenance/backups")
                Loading(backups)
                Text("备份 ${backups.value.rows().size} 项")
                backups.value.rows().filter { it.text("status") == "completed" }.take(3).forEach { item ->
                    val id = pathId(item.text("id"))
                    Text(item.text("path"), style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton({ a.run {
                            val checked = requireNotNull(graph.api.value).request("maintenance/backups/$id/verify", "POST")
                            maintenanceNotice = checked.text("message")
                        } }) { Text("恢复演练") }
                        TextButton({ a.run {
                            val result = requireNotNull(graph.api.value).request("maintenance/backups/$id/restore", "POST")
                            maintenanceNotice = "恢复目录已准备好：${result.text("directory")}。停止 Core 后切换数据卷。"
                        } }) { Text("准备恢复") }
                    }
                }
                Button({ a.run {
                    requireNotNull(graph.api.value).request("maintenance/backups", "POST", JSONObject())
                    backups.reload()
                } }) { Text("创建备份") }
            }
            GlassPanel {
                MobileRow("任务与日志") { a.nav.open(Page("jobs")) }
                TextButton({ a.run {
                    val result = requireNotNull(graph.api.value).request("maintenance/database")
                    maintenanceNotice = if (result.optBoolean("ok")) "SQLite 体检通过" else "数据库需要检查"
                } }) { Text("数据库体检") }
                TextButton({ a.run {
                    val result = requireNotNull(graph.api.value).request("maintenance/database", "POST")
                    maintenanceNotice = "已重建 ${result.optInt("indexed")} 首曲目的搜索索引"
                } }) { Text("重建搜索索引") }
                Section("重新关联 HDD 文件")
                fun relink(apply: Boolean) = a.run {
                    archive = requireNotNull(graph.api.value).request("maintenance/cache", "POST",
                        json("action" to if (apply) "archive_relink" else "archive_preview"))
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton({ relink(false) }) { Text("预览关联") }
                    TextButton({ relink(true) }, enabled = archive?.optBoolean("online") == true &&
                        (archive?.optInt("found") ?: 0) > 0) { Text("恢复关联") }
                }
                archive?.let { report ->
                    Text(if (report.optBoolean("online")) "找到 ${report.optInt("found")} · 缺失 ${report.optInt("missing")} · 冲突 ${report.optInt("conflicts")} · 已恢复 ${report.optInt("restored")}"
                         else "长期入库磁盘未挂载，挂载后重新预览。")
                    report.rows("issues").forEach { issue ->
                        Text("${issue.text("title")} · " + if (issue.text("reason") == "missing") "缺失" else "冲突")
                    }
                }
                if (maintenanceNotice.isNotBlank()) Notice(maintenanceNotice)
            }
        } else if (kind == "core-library") item {
            GlassPanel {
                MobileRow("曲目资料校对与标签写回") { a.nav.open(Page("metadata-review")) }
                Section("音乐目录")
                page.value.rows().forEach { root -> Text(root.text("path")) }
                TextButton({ a.run {
                    requireNotNull(graph.api.value).request("library/scan", "POST", JSONObject())
                    a.message = "扫描已加入后台任务"
                } }) { Text("扫描曲库") }
            }
            val settings = rememberPage(graph, "settings")
            val plugins = rememberPage(graph, "plugins")
            GlassPanel {
                Section("自动补齐与歌词")
                SettingSwitch("自动补齐曲库资料", value = settings.value.optBoolean("catalog_scrape_enabled")) { enabled ->
                    a.run {
                        requireNotNull(graph.api.value).request("settings", "PATCH", json("catalog_scrape_enabled" to enabled))
                        settings.reload()
                    }
                }
                val lyricsSources = plugins.value.rows().filter { plugin ->
                    plugin.optBoolean("enabled") && plugin.optJSONArray("capabilities")?.let { values ->
                        (0 until values.length()).any { values.optString(it) == "lyric_lookup_v1" }
                    } == true
                }
                listOf("default_lyric_source" to "默认歌词源", "translation_lyric_source" to "翻译歌词源").forEach { (key, label) ->
                    var open by remember(key) { mutableStateOf(false) }
                    val picked = settings.value.text(key)
                    Box {
                        TextButton({ open = true }) {
                            Text("$label · " + (lyricsSources.firstOrNull { it.text("id") == picked }?.text("name") ?: "自动"))
                        }
                        DropdownMenu(open, { open = false }) {
                            val choices = listOf("" to "自动") + lyricsSources.map { it.text("id") to it.text("name") }
                            choices.forEach { (id, title) ->
                                DropdownMenuItem(text = { Text(title) }, onClick = {
                                    open = false
                                    a.run {
                                        requireNotNull(graph.api.value).request("settings", "PATCH",
                                            json(key to if (id.isEmpty()) JSONObject.NULL else id))
                                        settings.reload()
                                    }
                                })
                            }
                        }
                    }
                }
            }
            val artwork = rememberPage(graph, "artwork-cache?limit=12&failed=true")
            GlassPanel {
                Loading(artwork)
                Section("封面异常")
                Text(android.text.format.Formatter.formatShortFileSize(graph.application, artwork.value.optLong("used_bytes")) + " · Core 图片占用")
                if (artwork.value.optBoolean("storage_low")) Notice("Core 数据盘余量不足，新图片暂缓保存")
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton({ a.run {
                        requireNotNull(graph.api.value).request("artwork-cache/check", "POST")
                        a.message = "已加入后台检查"
                    } }) { Text("检查并标记") }
                    TextButton({ artwork.reload() }) { Text("刷新状态") }
                }
                OrphanArtworkControl(graph, a) { artwork.reload() }
                artwork.value.rows().forEach { row ->
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text("${row.text("name")} · ${row.text("state")}", Modifier.weight(1f))
                        MobileIcon(Icons.Rounded.Refresh, "刷新${row.text("name")}") { a.run {
                            requireNotNull(graph.api.value).request("artwork-cache/refresh", "POST",
                                json("ids" to org.json.JSONArray(listOf(row.text("id")))))
                            a.message = "已加入后台刷新"
                        } }
                    }
                }
            }
        } else {
            items(page.value.rows(), key = { it.text("id") }) { row ->
                GlassPanel {
                    val id = row.text("id")
                    val status = row.text("status")
                    Text(row.text("username", row.text("name", row.text("label", row.text("target", row.text("kind"))))),
                        style = MaterialTheme.typography.titleMedium)
                    if (kind == "guests") MobileRow("权限与状态",
                        if (row.optBoolean("enabled")) "启用" else "停用", Icons.Rounded.PersonOutline) {
                        guest = row
                    }
                    else {
                        Text(listOf(status, row.text("phase"), row.text("error")).filter(String::isNotBlank).joinToString(" · "))
                        val next = when (status) {
                            "running", "pending", "waiting" -> "paused" to "暂停"
                            "paused", "interrupted" -> "running" to "继续"
                            "failed", "unable" -> "retry" to "重试"
                            else -> null
                        }
                        next?.let { (value, title) -> TextButton({ a.run {
                            requireNotNull(graph.api.value).request("jobs/${pathId(id)}", "PATCH", json("status" to value))
                            page.reload()
                        } }) { Text(title) } }
                    }
                }
            }
            if (!page.busy && page.error.isBlank() && page.value.rows().isEmpty()) item { Notice("暂无记录") }
        }
    }
    guest?.let { entry -> GuestEditor(graph, a, entry, { guest = null }) { guest = null; page.reload() } }
}

@Composable
private fun GuestEditor(graph: AppGraph, a: Actions, guest: JSONObject, close: () -> Unit, saved: () -> Unit) {
    val scope = guest.child("policy")
    val editing = guest.has("id")
    val configured = rememberPage(graph, "plugins")
    val passwordMask = androidx.compose.ui.text.input.PasswordVisualTransformation()
    var name by remember { mutableStateOf(guest.text("username")) }
    var password by remember { mutableStateOf("") }
    var currentPassword by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    var cache by remember { mutableStateOf(scope.optBoolean("local_cache")) }
    var library by remember { mutableStateOf(scope.optBoolean("local_library")) }
    var limit by remember { mutableStateOf((scope.optLong("bandwidth_bytes_per_second") / 1024).toString()) }
    var enabled by remember { mutableStateOf(guest.optBoolean("enabled", true)) }
    var providers by remember {
        val values = scope.optJSONArray("providers")
        mutableStateOf(if (values == null) emptySet() else (0 until values.length()).map(values::optString).toSet())
    }
    MobileSheet(if (editing) "外部访客权限" else "添加外部访客", close) {
        Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
            StudioField(name, { name = it }, "账号")
            StudioField(password, { password = it }, if (editing) "新密码，可留空" else "密码",
                visualTransformation = passwordMask)
            if (editing) SettingSwitch("账号启用", "", enabled) { enabled = it }
            SettingSwitch("可访问目录曲库", "", library) { library = it }
            SettingSwitch("可访问音乐缓存", "", cache) { cache = it }
            val map = configured.value.rows().filter { it.text("kind") != "extension" }
                .associate { it.text("id") to it.text("name", it.text("id")) }
            for (id in (map.keys + providers)) {
                SettingSwitch(map[id] ?: id, "", id in providers) { active ->
                    providers = if (active) providers + id else providers - id
                }
            }
            StudioField(limit, { limit = it.filter(Char::isDigit).take(7) }, "带宽上限 · KiB/s，0 为不限")
            StudioField(currentPassword, { currentPassword = it }, "当前管理员密码", visualTransformation = passwordMask)
            StudioField(code, { code = it }, "管理员动态码（如已启用）")
            Button({ a.run {
                val body = json("username" to name.trim(), "current_password" to currentPassword,
                    "totp" to code, "policy" to json(
                        "local_cache" to cache, "local_library" to library, "providers" to org.json.JSONArray(providers.toList()),
                        "bandwidth_bytes_per_second" to (limit.toLongOrNull() ?: 0) * 1024,
                    ))
                if (editing) {
                    body.put("enabled", enabled)
                    if (password.isNotEmpty()) body.put("new_password", password)
                    requireNotNull(graph.api.value).request("auth/external-accounts/${pathId(guest.text("id"))}", "PATCH", body)
                } else {
                    body.put("password", password)
                    requireNotNull(graph.api.value).request("auth/external-accounts", "POST", body)
                }
                password = ""; currentPassword = ""; code = ""
                saved()
            } }, enabled = name.isNotBlank() && currentPassword.isNotBlank() && (editing || password.isNotBlank())) {
                Text("保存")
            }
        }
    }
}

@Composable
internal fun TrackDetails(graph: AppGraph, page: Page, a: Actions) {
    var editing by remember(page.id) { mutableStateOf(false) }
    val data = rememberPage(graph, "library/tracks/${pathId(page.id)}")
    val track = data.value.takeIf { it.has("id") }?.let(::Track) ?: a.selectedTrack?.takeIf { it.id == page.id }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(24.dp)) {
        Loading(data)
        if (track != null) {
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                Artwork(graph, track.cover, Modifier.size(78.dp), radius = 16)
                Column {
                    Text(track.title, style = display(24, 29))
                    Text(track.artist)
                }
            }
            GlassPanel {
                Text("专辑  ${track.album}")
                Text("格式  ${track.specification(false)}", style = Tabular)
                Text("时长  ${duration(track.duration)}", style = Tabular)
                val path = track.raw.text("file_path", track.raw.text("path"))
                if (path.isNotBlank()) Text(path)
            }
            GlassPanel {
                if (graph.api.value?.session?.admin == true) {
                    MobileRow("编辑资料与封面") { editing = true }
                }
                MobileRow("跨源同曲版本", icon = Icons.Rounded.Layers) {
                    a.nav.open(Page("tracks", track.id, "跨源同曲版本", "library/tracks/${pathId(track.id)}/versions"))
                }
            }
        }
    }
    if (editing && track != null) {
        val details = rememberPage(graph, "library/catalog/track/${pathId(track.id)}/profile")
        if (!details.value.has("revision")) {
            MobileSheet("编辑资料", { editing = false }) { Loading(details) }
        } else {
            EditProfile(graph, a, Page("track", track.id), details.value.child("profile"),
                details.value.optLong("revision"), { editing = false }) { data.reload() }
        }
    }

}


@Composable
private fun AccountSecurity(graph: AppGraph, a: Actions, account: PageData) {
    val enabled = account.value.optBoolean("totp_enabled")
    var sheet by remember { mutableStateOf(false) }
    MobileRow("两步验证", if (enabled) "已启用" else "未启用", Icons.Rounded.Security) { sheet = true }
    if (!sheet) return
    var password by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    var secret by remember { mutableStateOf("") }
    var recovery by remember { mutableStateOf(emptyList<String>()) }
    MobileSheet("两步验证", { sheet = false }) {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (recovery.isNotEmpty()) {
                Text("请保存这些一次性恢复码")
                recovery.forEach { Text(it, style = Tabular) }
                Button({ sheet = false }) { Text("完成") }
            } else if (secret.isNotBlank()) {
                Text("在验证器中添加此密钥")
                androidx.compose.foundation.text.selection.SelectionContainer { Text(secret, style = Tabular) }
                StudioField(code, { code = it.filter(Char::isDigit).take(6) }, "6 位动态码")
                Button({ a.run {
                    val reply = requireNotNull(graph.api.value).request("auth/totp/confirm", "POST", json("code" to code))
                    recovery = reply.optJSONArray("recovery_codes")?.let { values ->
                        List(values.length()) { values.optString(it) }
                    }.orEmpty()
                    secret = ""; code = ""; password = ""
                    account.reload()
                } }, enabled = code.length == 6) { Text("确认启用") }
            } else {
                StudioField(password, { password = it }, "当前密码",
                    visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation())
                if (enabled) StudioField(code, { code = it }, "动态码或恢复码")
                Button({ a.run {
                    val api = requireNotNull(graph.api.value)
                    val credentials = json("current_password" to password, "totp" to code)
                    if (enabled) {
                        api.request("auth/totp/disable", "POST", credentials)
                        password = ""; code = ""; sheet = false
                        account.reload()
                    } else {
                        secret = api.request("auth/totp/start", "POST", credentials).text("secret")
                        password = ""
                    }
                } }, enabled = password.isNotBlank() && (!enabled || code.isNotBlank())) {
                    Text(if (enabled) "关闭两步验证" else "开始设置")
                }
            }
        }
    }
}
