@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale

private val sectionNames = linkedMapOf(
    "albums" to "最近入库专辑", "daily" to "今日推荐", "tracks" to "最近常听", "artists" to "喜爱艺人", "recent" to "最近播放",
)

@Composable
fun HomePage(graph: AppGraph, a: Actions, player: () -> Unit) {
    val api by graph.api.collectAsStateWithLifecycle()
    val failure by graph.connectionError.collectAsStateWithLifecycle()
    val resume by graph.recovery.offered.collectAsStateWithLifecycle()
    val state = graph.runtime.state.collectAsStateWithLifecycle()
    val local by remember(state) { derivedStateOf(structuralEqualityPolicy()) { state.value.track to state.value.playing } }
    val zone = selectedPlaybackZone(graph)
    val isLocal = zone.local(graph)
    val activeTrack = (if (isLocal) local.first else null) ?: remember(zone) { zone.optJSONObject("track")?.let(::Track) }
    val current = activeTrack ?: resume?.track
    val page = rememberPage(graph, "library/home")
    val tracks = remember(page.value) { page.value.rows("tracks") }
    val albums = remember(page.value) { page.value.rows("albums").ifEmpty { page.value.rows("recent_albums") } }
    val artists = remember(page.value) { page.value.rows("artists") }
    val date = remember { LocalDateTime.now() }
    val greeting = when (date.hour) { in 5..10 -> "早上好"; in 11..13 -> "中午好"; in 14..17 -> "下午好"; else -> "夜晚好" }
    var edit by remember { mutableStateOf(false) }
    var sections by remember { mutableStateOf(graph.preferences.homeSections) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = dockContentPadding(),
        verticalArrangement = Arrangement.spacedBy(20.dp)) {
        item {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text("$greeting，${api?.session?.username.orEmpty()}", style = if (api?.session?.username.orEmpty().length > 6) display(22, 30) else display(30, 35),
                        maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(date.format(DateTimeFormatter.ofPattern("M 月 d 日 · EEEE", Locale.SIMPLIFIED_CHINESE)),
                        color = LocalMobileColors.current.muted, style = MaterialTheme.typography.bodySmall)
                }
                CorePill(api != null && failure.isBlank()) { a.nav.open(Page("core")) }
                MobileIcon(MobileIcons.Search, "搜索", soft = true) { a.nav.open(Page("search")) }
            }
        }
        if (current != null) item("now-playing") {
            val playing = if (isLocal) local.second else zone.text("status") == "playing"
            val c = LocalMobileColors.current
            val accent = albumTones(graph, current.cover, AlbumTones(c.accent, Color(0xff647d8c))).second
            val tint by animateColorAsState(accent, tween(if (LocalReducedMotion.current) 0 else 800, easing = MobileEase), label = "hero")
            Row(Modifier.fillMaxWidth().heightIn(min = 82.dp)
                .background(Brush.horizontalGradient(listOf(c.raised, tint.copy(alpha = .24f))), GlassShape)
                .border(1.dp, c.line, GlassShape).clickable(onClick = player).padding(12.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Artwork(graph, current.cover, Modifier.size(58.dp), radius = 16, identity = current.id, retainWhileLoading = true)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        if (playing) Icon(MobileIcons.Wave, null, Modifier.size(13.dp), c.accent)
                        Text(listOf(if (playing) "正在聆听" else "上次播放", current.specification())
                            .filter(String::isNotBlank).joinToString(" · "), color = c.secondary,
                            style = Tabular.merge(MaterialTheme.typography.labelSmall), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Text(current.title, style = display(19, 23), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(listOf(current.artist, current.album).filter(String::isNotBlank).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall, color = c.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                MobileIcon(if (playing) MobileIcons.Pause else MobileIcons.Play, if (playing) "暂停" else "继续聆听",
                    size = 44, primary = true) {
                    a.run {
                        if (activeTrack == null && resume != null) graph.recovery.resume()
                        else graph.runtime.control(if (playing) "pause" else "play")
                    }
                }
            }
        }
        if (page.busy && page.value.length() == 0 || page.error.isNotBlank()) item { Loading(page) }
        for (section in sections) when (section) {
            "recent" -> item("recent") {
                val history = rememberPage(graph, "stats/history?limit=40")
                val recent = remember(history.value) { recentRows(history.value) }
                Section("最近播放") { a.nav.open(Page("recent")) }
                Loading(history)
                recent.take(5).forEachIndexed { index, song -> TrackRow(graph, Track(song), a, { a.play(recent, index) }) }
            }
            "albums" -> item("albums") {
                Section("最近入库专辑") { a.nav.root("library") }
                if (albums.isEmpty() && !page.busy) Notice("还没有入库专辑")
                LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(albums, key = { it.text("id") }) { album ->
                        AlbumCard(graph, album, a) { a.nav.open(Page("album", album.text("id"), album.text("title"))) }
                    }
                }
            }
            "daily" -> {
                item("daily") { DailyRail(graph, a) }
                item("explore") { ExplorationRail(graph, a) }
            }
            "tracks" -> if (tracks.isNotEmpty()) item("tracks") {
                Section("最近常听") { a.nav.open(Page("stats")) }
                tracks.take(4).forEachIndexed { index, song -> TrackRow(graph, Track(song), a, { a.play(tracks, index) }) }
            }
            "artists" -> if (artists.isNotEmpty()) item("artists") {
                Section("喜爱艺人") { a.nav.open(Page("library", path = "artists")) }
                LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                    items(artists, key = { it.text("id") }) { artist ->
                        Column(Modifier.width(82.dp).clickable {
                            a.nav.open(Page("artist", artist.text("id"), artist.text("name")))
                        }, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(7.dp)) {
                            Artwork(graph, artist.text("cover_url"), Modifier.size(76.dp), round = true,
                                identity = artist.text("id"))
                            Text(artist.text("name"), maxLines = 1, overflow = TextOverflow.Ellipsis,
                                style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
        }
        item { Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            TextButton({ edit = true }) { Icon(Icons.Rounded.Tune, null, Modifier.size(17.dp)); Spacer(Modifier.width(6.dp)); Text("定制首页模块") }
        } }
    }
    if (edit) MobileSheet("定制首页模块", { edit = false }) {
        val order = sections + sectionNames.keys.filterNot { it in sections }
        for (id in order) {
            Row(Modifier.fillMaxWidth().heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(sectionNames.getValue(id), Modifier.weight(1f))
                MobileIcon(Icons.Rounded.KeyboardArrowUp, "上移${sectionNames.getValue(id)}", enabled = sections.indexOf(id) > 0) {
                    val i = sections.indexOf(id)
                    if (i > 0) sections = sections.toMutableList().apply { add(i - 1, removeAt(i)) }
                    graph.preferences.homeSections = sections
                }
                Switch(id in sections, {
                    sections = if (it) sections + id else sections - id
                    graph.preferences.homeSections = sections
                })
            }
        }
    }
}

@Composable
internal fun DailyPage(graph: AppGraph, a: Actions, limit: Int? = null) {
    val page = if (limit == null) rememberPage(graph, "recommendations/daily") else explorationPage(graph, limit)
    val tracks = page.value.rows("items").ifEmpty { page.value.rows("tracks") }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(20.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        item {
            Loading(page)
            if (tracks.isNotEmpty()) Button({ a.play(tracks) }) { Text("播放全部") }
            else if (!page.busy && page.error.isBlank()) Notice(when {
                limit == null -> "今天的私享歌单尚未生成"
                page.value.optBoolean("pending") -> "正在选曲…"
                else -> "暂无可用曲目"
            })
        }
        itemsIndexed(tracks, key = { index, row -> "${row.text("id")}:$index" }) { index, row ->
            TrackRow(graph, Track(row), a, { a.play(tracks, index) })
        }
    }
}
