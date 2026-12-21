@file:OptIn(
    androidx.media3.common.util.UnstableApi::class,
    androidx.compose.material3.ExperimentalMaterial3Api::class,
)

package com.rmusic.nativeapp.ui

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.unit.*
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.rmusic.core.*
import com.rmusic.media.*
import com.rmusic.nativeapp.AppGraph
import kotlinx.coroutines.*
import org.json.JSONObject

private val rates =
    listOf(44100, 48000, 88200, 96000, 176400, 192000, 352800, 384000, 705600, 768000).map {
        it.toString() to "${it/1000.0} kHz"
    }

@Composable
internal fun SettingSwitch(
    title: String,
    detail: String = "",
    value: Boolean,
    change: (Boolean) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(end = 16.dp)) {
            Text(title)
            if (detail.isNotBlank())
                Text(
                    detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
        }
        Switch(value, change)
    }
}

@Composable
fun SettingsPage(graph: AppGraph, a: Actions, section: String) {
    val p by graph.preferences.policy.collectAsStateWithLifecycle()
    var music by remember {
        mutableFloatStateOf(graph.preferences.musicBytes.toFloat() / LocalPreferences.GiB)
    }
    var used by remember { mutableLongStateOf(0) }
    LaunchedEffect(section) { used = withContext(Dispatchers.IO) { graph.mediaCache.bytes() } }
    var resumeDownloads by remember { mutableStateOf(graph.preferences.resumeDownloads) }
    var name by remember { mutableStateOf(graph.preferences.clientName) }
    var backgroundControl by remember { mutableStateOf(graph.preferences.backgroundControl) }
    var mixWithOtherApps by remember { mutableStateOf(graph.preferences.mixWithOtherApps) }
    fun save(next: ListeningPolicy) = a.run { graph.preferences.save(next) }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(22.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        if (section == "settings") item { SettingsLinks(a) }
        if (section == "quality") item {
            GlassPanel {
                Section("播放行为")
                SettingSwitch("与其他应用同时播放", "其他应用播放音频时，R-Music 继续播放", mixWithOtherApps) { enabled ->
                    graph.runtime.mixWithOtherApps(enabled)
                    mixWithOtherApps = enabled
                }
            }
            GlassPanel {
                Section("外出与音质")
                Choice(
                    "网络策略",
                    p.networkMode,
                    listOf("auto" to "自动", "wifi" to "Wi-Fi 音质", "mobile" to "外出省流"),
                ) {
                    save(p.copy(networkMode = it))
                }
                SettingSwitch("外出使用 Opus", "明确有损；Wi-Fi 重播恢复兼容的无损格式", p.mobileOpus) {
                    save(p.copy(mobileOpus = it))
                }
                Choice(
                    "Opus",
                    p.opusKbps.toString(),
                    listOf(64, 96, 128, 160, 192, 256, 320).map { it.toString() to "$it kbps" },
                ) {
                    save(p.copy(opusKbps = it.toInt()))
                }
                Spacer(Modifier.height(12.dp))
                Choice("外出采样率上限", p.mobileMaxRate.toString(), rates) {
                    save(p.copy(mobileMaxRate = it.toInt()))
                }
                Choice(
                    "外出位深上限",
                    p.mobileMaxBits.toString(),
                    listOf("16" to "16 bit", "24" to "24 bit", "32" to "32 bit"),
                ) {
                    save(p.copy(mobileMaxBits = it.toInt()))
                }
                Spacer(Modifier.height(12.dp))
                Choice("Wi-Fi 采样率上限", p.wifiMaxRate.toString(), rates) {
                    save(p.copy(wifiMaxRate = it.toInt()))
                }
                Choice(
                    "Wi-Fi 位深上限",
                    p.wifiMaxBits.toString(),
                    listOf("16" to "16 bit", "24" to "24 bit", "32" to "32 bit"),
                ) {
                    save(p.copy(wifiMaxBits = it.toInt()))
                }
                Text(
                    "不主动升频。超出输出能力或上限时由 Core 转换，DSD 始终在 Core 解码。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Choice(
                    "网络预取",
                    p.bufferSeconds.toString(),
                    listOf(5, 10, 15, 30, 60).map { it.toString() to "$it 秒" },
                ) {
                    save(p.copy(bufferSeconds = it.toInt()))
                }
            }
        }
        if (section == "quality") item {
            GlassPanel {
                Section("缓存与下载")
                SettingSwitch("重新打开后继续下载", "只恢复被系统中断的任务；手动暂停保持暂停", resumeDownloads) {
                    resumeDownloads = it
                    graph.preferences.resumeDownloads = it
                }
                val budget = music.toInt().coerceIn(1, 16)
                Text("音频缓存 · 始终启用", style = MaterialTheme.typography.titleMedium)
                Text("已用 ${used / (1024 * 1024)} MiB / $budget GiB", style = Tabular)
                LinearProgressIndicator(
                    progress = { (used.toDouble() / (budget * LocalPreferences.GiB)).toFloat().coerceIn(0f, 1f) },
                    modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
                )
                Slider(music, { music = it }, valueRange = 1f..16f, steps = 14,
                    onValueChangeFinished = { a.run {
                        val next = music.toInt().coerceIn(1, 16) * LocalPreferences.GiB
                        withContext(Dispatchers.IO) { graph.mediaCache.resize(next); used = graph.mediaCache.bytes() }
                        graph.preferences.musicBytes = next
                    } })
                Spacer(Modifier.height(10.dp))
                Text(
                    "超限回收较久未用的缓存；播放中的内容暂时保留。已导出文件不参与回收。",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                TextButton({ a.nav.open(Page("downloads")) }) { Text("管理下载与缓存") }
            }
        }
        if (section == "settings") item {
            GlassPanel {
                Section("设备身份")
                SettingSwitch("后台远程控制", "保留常驻通知，允许其他设备控制此播放端", backgroundControl) { enabled ->
                    a.run {
                        graph.runtime.setBackgroundControl(enabled)
                        backgroundControl = enabled
                    }
                }
                OutlinedTextField(
                    name,
                    { name = it },
                    label = { Text("设备名称") },
                    modifier = Modifier.fillMaxWidth(),
                )
                Button({
                    a.run {
                        graph.preferences.clientName = name
                        graph.runtime.rename(name)
                        val zone =
                            graph.runtime.zones.value.firstOrNull {
                                it.text("endpoint_id") == graph.preferences.endpointId
                            }
                        if (zone != null)
                            graph.api.value!!.request(
                                "zones/${pathId(zone.text("id"))}",
                                "PATCH",
                                json("name" to name),
                            )
                        a.message = "设备名称已保存"
                    }
                }) {
                    Text("保存名称")
                }
                Text(
                    graph.api.value?.session?.address.orEmpty(),
                    style = MaterialTheme.typography.bodySmall,
                )
                OutlinedButton({ graph.logout() }) { Text("退出 Core") }
            }
        }
    }
}

@Composable
fun DevicesPage(graph: AppGraph, a: Actions, localOnly: Boolean = false) {
    val zones by graph.runtime.zones.collectAsStateWithLifecycle()
    val endpoints by graph.runtime.outputEndpoints.collectAsStateWithLifecycle()
    val selected by graph.runtime.selectedZone.collectAsStateWithLifecycle()
    val p by graph.preferences.policy.collectAsStateWithLifecycle()
    var settings by remember { mutableStateOf(localOnly) }
    var outputs by remember { mutableStateOf(graph.devices.list()) }
    LaunchedEffect(graph) { graph.runtime.refreshOutputEndpoints() }
    val registered = if (localOnly) emptyList() else zones.filter { it.text("endpoint_id") in endpoints }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(22.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item {
            GlassPanel {
                MobileRow("本机输出与 USB DAC", icon = Icons.Rounded.Headphones) { settings = true }
                if (!localOnly) MobileRow("设备组合", icon = Icons.Rounded.SpeakerGroup) { a.nav.open(Page("groups")) }
            }
        }
        if (!localOnly && registered.isEmpty()) item { Notice("暂无已注册的播放设备") }
        items(
            registered.sortedBy { if (it.text("endpoint_id") == graph.preferences.endpointId) 0 else 1 },
            key = { it.text("id") },
        ) { z ->
            val endpoint = endpoints[z.text("endpoint_id")]
            val online = endpoint?.optBoolean("online") == true
            GlassPanel(Modifier.fillMaxWidth()) {
                if (z.text("endpoint_id") == graph.preferences.endpointId)
                    OutlinedButton({ settings = true }) {
                        Icon(Icons.Rounded.Tune, null)
                        Text("输出方式与设备")
                    }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Rounded.Speaker, null)
                    Column(Modifier.weight(1f).padding(start = 12.dp)) {
                        Text(z.playbackName(graph), style = MaterialTheme.typography.titleMedium)
                        endpoint?.text("bridge_version")?.takeIf { it.isNotBlank() }?.let {
                            Text("网桥 v$it", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        Text(
                            if (online) z.child("track").text("title", "未播放") else "离线",
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    RadioButton(
                        selected == z.text("id"),
                        { graph.runtime.selectZone(z.text("id")) },
                        enabled = online,
                    )
                }
                Row {
                    TextButton({
                        graph.runtime.selectZone(z.text("id"))
                        a.run {
                            graph.runtime.control(
                                if (z.text("status") == "playing") "pause" else "play"
                            )
                        }
                    }, enabled = online && (z.optJSONObject("track") != null || z.queueCount() > 0)) {
                        Text(if (z.text("status") == "playing") "暂停" else "播放")
                    }
                    TextButton({
                        graph.runtime.selectZone(z.text("id"))
                        a.run { graph.runtime.control("next") }
                    }, enabled = online && z.queueCount() > 0) {
                        Text("下一首")
                    }
                }
                OutputVolumeSlider(graph, a, z, endpoint)
            }
        }
    }
    if (settings)
        MobileSheet("Android 输出", { settings = false }) {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Choice(
                    "路由",
                    p.deviceId.toString(),
                    listOf("0" to "系统默认输出") +
                        outputs.map { it.id.toString() to "${it.name} · ${it.type}" },
                ) {
                    graph.preferences.save(
                        p.copy(deviceId = it.toInt(), outputMode = OutputMode.AUTO)
                    )
                }
                val device = outputs.firstOrNull { it.id == p.deviceId }
                val options =
                    listOf(
                        OutputMode.AUTO to "自动兼容（Float优先）",
                        OutputMode.TRACK_INTEGER to "AudioTrack 整数",
                        OutputMode.TRACK_FLOAT to "AudioTrack Float",
                    ) +
                        if (device?.bitPerfect == true)
                            listOf(OutputMode.USB_BITPERFECT to "USB 原样输出")
                        else emptyList()
                Choice("输出方式", p.outputMode.name, options.map { it.first.name to it.second }) {
                    graph.preferences.save(p.copy(outputMode = OutputMode.valueOf(it)))
                }
                Text(
                    "${device?.name ?: "系统默认输出"}\n${device?.rates?.joinToString {"${it/1000.0} kHz"}.orEmpty()}",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    "设置应用于下一次播放。共享路径的系统混音器格式、蓝牙实际编码可能不公开；不猜测。USB 原样仅向实际报告对应能力的设备开放。",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
}

@Composable
fun CorePage(graph: AppGraph, a: Actions) {
    val page = rememberPage(graph, "settings")
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(22.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        val api = graph.api.value
        var result by remember { mutableStateOf("") }
        var testing by remember { mutableStateOf(false) }
        GlassPanel {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                CoreGlyph(Modifier.size(27.dp))
                Text("Core", style = MaterialTheme.typography.titleLarge)
            }
            Text(api?.session?.address.orEmpty())
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton({ graph.retryConnection(); page.reload() }) { Text("重新连接") }
                Button({
                    testing = true
                    a.run {
                        try {
                            val (latency, rate) = requireNotNull(api).measureConnection()
                            result = java.lang.String.format(java.util.Locale.ROOT, "%d ms · %.1f Mbps", latency, rate)
                        } finally { testing = false }
                    }
                }, enabled = !testing) { Text(if (testing) "测速中" else "链路测速") }
            }
            if (result.isNotEmpty()) Text(result, style = Tabular)
        }
        Loading(page)
        if (graph.api.value?.session?.admin == true)
            GlassPanel {
                Section("移动音频")
                SettingSwitch(
                    "允许 Android 外出 Opus",
                    "只允许显式选择的有损省流请求；不修改存储原件",
                    page.value.optBoolean("mobile_opus_enabled"),
                ) { enabled ->
                    a.run {
                        graph.api.value!!.request(
                            "settings",
                            "PATCH",
                            json("mobile_opus_enabled" to enabled),
                        )
                        page.reload()
                    }
                }
            }
        MobileRow("连接与访问") { a.nav.open(Page("account")) }
        MobileRow("全部设置") { a.nav.open(Page("settings")) }
    }
}

@Composable
internal fun CoreStoragePage(graph: AppGraph, a: Actions) {
    var scope by remember { mutableStateOf("temporary") }
    var preview by remember { mutableStateOf<JSONObject?>(null) }
    var working by remember { mutableStateOf(false) }
    val page = rememberPage(graph, "cache?limit=30&scope=$scope")
    val tiers = page.value.child("tiers")
    val fields = listOf(
        Triple("memory","memory_limit_bytes","RAM 上限（MiB）"),
        Triple("ssd","limit_bytes","SSD 上限（GiB）"),
        Triple("archive","archive_limit_bytes","HDD 上限（GiB）"),
    )
    var editing by remember { mutableStateOf(false) }
    var limits by remember { mutableStateOf<Map<String, String>>(emptyMap()) }
    fun unit(tier: String) = if (tier == "memory") 1024L * 1024 else LocalPreferences.GiB
    fun prune(dryRun: Boolean) = a.run {
        working = true
        try {
            val result = requireNotNull(graph.api.value).request("cache/prune", "POST",
                json("scope" to scope, "older_than_days" to 90, "dry_run" to dryRun))
            if (dryRun) preview = result else {
                a.message = "已清理 ${result.optInt("deleted_count")} 首"
                preview = null
                page.reload()
            }
        } finally { working = false }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(20.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item {
            Loading(page)
            GlassPanel {
                Section("音频存储")
                listOf("memory" to "RAM 完整下载", "ssd" to "SSD 临时缓存", "archive" to "HDD 长期入库").forEach { (id, label) ->
                    val tier = tiers.child(id)
                    val used = android.text.format.Formatter.formatShortFileSize(graph.application, tier.optLong("used_bytes"))
                    val limit = if (tier.isNull("limit_bytes")) "未配置" else android.text.format.Formatter.formatShortFileSize(graph.application, tier.optLong("limit_bytes"))
                    Text("$label · $used / $limit", style = Tabular)
                }
                if (tiers.child("archive").has("available") && !tiers.child("archive").optBoolean("available")) {
                    Notice("长期入库磁盘离线或未配置")
                }
                TextButton({
                    editing = !editing
                    if (editing) limits = fields.associate { (tier, key, _) ->
                        val value = tiers.child(tier).optLong("limit_bytes")
                        key to if (value > 0 || tier == "memory") (value.toDouble() / unit(tier)).toString() else ""
                    }
                }, enabled = !page.busy && tiers.length() != 0) { Text("调整容量") }
                if (editing) {
                    fields.forEach { (_, key, label) ->
                        OutlinedTextField(limits[key].orEmpty(), { limits = limits + (key to it) },
                            label = { Text(label) }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    }
                    Button({ a.run {
                        val patch = JSONObject()
                        fields.forEach { (tier, key, _) ->
                            val raw = limits[key].orEmpty().trim()
                            if (raw.isNotEmpty()) {
                                val value = raw.toDoubleOrNull()
                                require(value != null && value.isFinite() && (if (tier == "memory") value >= 0 else value > 0)) {
                                    "请输入有效的容量"
                                }
                                patch.put(key, (value * unit(tier)).toLong())
                            }
                        }
                        requireNotNull(graph.api.value).request("cache", "PATCH", patch)
                        editing = false
                        page.reload()
                    } }) { Text("保存容量") }
                }

            }
        }
        item {
            GlassPanel {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    listOf("temporary" to "RAM／SSD", "archive" to "HDD").forEach { (id, label) ->
                        FilterChip(selected = scope == id, enabled = !working,
                            onClick = { scope = id; preview = null }, label = { Text(label) })
                    }
                }
                Text("预览超过 90 天未听的歌曲")
                TextButton({ prune(true) }, enabled = !working && !page.busy) { Text("预览清理范围") }
                preview?.let { result ->
                    val count = result.optInt("eligible_count")
                    Text("可清理 $count 首 · 豁免 ${result.optInt("protected_count")} 首", style = Tabular)
                    TextButton({ prune(false) }, enabled = !working && count > 0) { Text("清理这 $count 首") }
                }
            }
        }
        items(page.value.rows("entries"), key = { it.text("id") }) { item ->
            GlassPanel { Text(item.text("title", item.text("track_id"))) }
        }
    }
}
