@file:OptIn(
    androidx.media3.common.util.UnstableApi::class,
    androidx.compose.material3.ExperimentalMaterial3Api::class,
    androidx.compose.foundation.ExperimentalFoundationApi::class,
)

package com.rmusic.nativeapp.ui

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.*
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.*
import com.rmusic.core.*
import com.rmusic.nativeapp.*
import kotlinx.coroutines.*

@Composable
fun DiscoveryPage(graph: AppGraph, a: Actions) {
    var source by rememberSaveable { mutableStateOf("all") }
    val plugins = rememberPage(graph, "plugins")
    val providers = remember(plugins.value) { plugins.value.connectedMusicSources().associateBy { it.text("id") } }
    val selected = providers[source]
    Column(Modifier.fillMaxSize()) {
        if (plugins.busy && providers.isEmpty() || plugins.error.isNotBlank()) {
            Box(Modifier.padding(horizontal = 20.dp)) { Loading(plugins) }
        }
        if (providers.isNotEmpty()) {
            StudioTabs(if (selected == null) "all" else source,
                listOf("all" to "全部音源") + providers.map { (id, provider) -> id to provider.text("name") },
                change = { source = it }, modifier = Modifier.padding(horizontal = 20.dp).padding(bottom = 8.dp))
        }
        if (selected != null) ProviderMediaPage(graph, a, selected)
        else AllSourcesDiscovery(graph, a, providers.keys)
    }
}

@Composable
private fun AllSourcesDiscovery(graph: AppGraph, a: Actions, providers: Set<String>) {
    val path = "recommendations/discover?limit=24"
    val data = rememberPage(graph, "$path&quick=true", revalidate = path)
    val rows = remember(data.value, providers) {
        val value = data.value
        (value.rows() + value.rows("sections").flatMap { it.rows() }).distinctBy { it.text("id") }.filter {
            it.text("source") == "local" || it.text("source") in providers
        }
    }
    var expanded by rememberSaveable { mutableStateOf(false) }
    val highResolutionPath = "library/tracks?storage=owned&min_rate=88200&min_depth=24"
    val highResolution = rememberPage(graph, "$highResolutionPath&limit=1")
    val c = LocalMobileColors.current
    LazyColumn(Modifier.fillMaxSize(), contentPadding = dockContentPadding(),
        verticalArrangement = Arrangement.spacedBy(24.dp)) {
        item {
            Section("为你推荐")
            LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                items(buildList {
                    add(Triple("今日私享", "根据常听歌曲和收藏", Icons.Rounded.LibraryMusic))
                    if (providers.isNotEmpty()) add(Triple("在线探索", "浏览平台曲库", Icons.Rounded.TravelExplore))
                }) { (title, subtitle, icon) ->
                    Column(Modifier.width(175.dp).heightIn(min = 104.dp)
                        .background(androidx.compose.ui.graphics.Brush.linearGradient(listOf(c.accentSoft, c.subtle)), GlassShape)
                        .clickable { a.nav.open(Page(if (title == "今日私享") "daily" else "recommendations")) }
                        .padding(13.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Icon(icon, null, Modifier.size(19.dp), c.accent)
                        Text(title, style = MaterialTheme.typography.titleMedium)
                        Text(subtitle, color = c.secondary, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
        item {
            Section("猜你喜欢", if (rows.size > 10 && !expanded) ({ expanded = true }) else null)
            Loading(data)
        }
        if (rows.isEmpty() && !data.busy && data.error.isBlank()) item {
            GlassPanel {
                MobileRow(if (providers.isEmpty()) "搜索曲库" else "搜索在线音乐", icon = Icons.Rounded.Search) {
                    a.nav.open(Page("search"))
                }
            }
        }
        itemsIndexed(if (expanded) rows else rows.take(10), key = { _, row -> row.text("id") }) { index, row ->
            TrackRow(graph, Track(row), a, { a.play(rows, index) })
        }
        if (expanded && rows.size > 10) item {
            TextButton(onClick = { expanded = false }) { Text("收起推荐") }
        }
        item {
            Section("探索曲库")
            GlassPanel {
                if (highResolution.value.rows().isNotEmpty()) {
                    MobileRow("高解析曲库", "已入库的 24 bit · 88.2 kHz 及以上曲目", Icons.Rounded.HighQuality) {
                        a.nav.open(Page("tracks", name = "高解析曲库", path = highResolutionPath))
                    }
                    HorizontalDivider(color = c.line)
                }
                MobileRow("同曲多版本", "搜索曲目后，在更多菜单对比版本", Icons.Rounded.Layers) {
                    a.nav.open(Page("search"))
                }
            }
        }
    }
}
