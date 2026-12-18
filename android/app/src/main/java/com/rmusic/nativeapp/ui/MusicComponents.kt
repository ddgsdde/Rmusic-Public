@file:OptIn(
    androidx.media3.common.util.UnstableApi::class,
    androidx.compose.material3.ExperimentalMaterial3Api::class,
    androidx.compose.foundation.ExperimentalFoundationApi::class,
)

package com.rmusic.nativeapp.ui

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.*
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import com.rmusic.core.*
import com.rmusic.nativeapp.*
import kotlinx.coroutines.*
import org.json.JSONObject

@Composable
fun Section(title: String, action: (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(
            title,
            Modifier.weight(1f),
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
        )
        if (action != null)
            IconButton(action) { Icon(Icons.AutoMirrored.Rounded.ArrowForward, "查看全部") }
    }
}

@Composable
fun AlbumCard(graph: AppGraph, v: JSONObject, a: Actions, onClick: () -> Unit) {
    Column(
        Modifier.width(142.dp)
    ) {
        Artwork(
            graph,
            v.text("cover_url", v.text("image_url")),
            Modifier.size(142.dp).clip(RoundedCornerShape(16.dp)).clickable(onClick = onClick),
            v.text("kind") == "artist",
            radius = 16,
        )
        Spacer(Modifier.height(10.dp))
        Text(
            v.text("title", v.text("name")),
            modifier = Modifier.clickable(onClick = onClick),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            fontWeight = FontWeight.Medium,
        )
        AlbumArtistLabel(v, a)
    }
}

@Composable
internal fun AlbumArtistLabel(album: JSONObject, a: Actions) {
    val artist = album.text("artist")
    if (artist.isNotBlank()) Text(
        artist, Modifier.clickable { a.albumArtist(album) },
        maxLines = 1, overflow = TextOverflow.Ellipsis,
        color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall,
    )
}

@Composable
fun ArtistLinks(t: Track, a: Actions, albumArtist: String = "", albumTracks: List<JSONObject> = emptyList()) {
    val albumCredit = albumArtist.takeIf { it.isNotBlank() && !it.equals(t.artist, ignoreCase = true) }
    val names = albumCredit?.let(::listOf) ?: t.displayArtistNames()
    Row(Modifier.horizontalScroll(rememberScrollState())) {
        names.forEachIndexed { i, name ->
            if (i > 0)
                Text(
                    " · ",
                    Modifier.padding(vertical = 8.dp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            Text(
                name,
                Modifier.clip(RoundedCornerShape(8.dp))
                    .clickable {
                        if (albumCredit != null) a.albumArtist(t.raw, t, albumTracks)
                        else a.entity(t, "artist", name)
                    }
                    .padding(vertical = 8.dp, horizontal = 2.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
            )
        }
    }
}

private fun Track.displayArtistNames(): List<String> {
    val display = data.optJSONArray("artist_display_names")
    return credits.map { it.text("name") }.filter(String::isNotBlank)
        .ifEmpty { if (display == null) emptyList() else List(display.length()) { display.optString(it) }.filter(String::isNotBlank) }
        .ifEmpty { artist.split(" / ").map(String::trim).filter(String::isNotEmpty) }
}

@Composable
fun TrackRow(
    graph: AppGraph, t: Track, a: Actions, play: () -> Unit,
    removeFromPlaylist: (() -> Unit)? = null, cacheInLibrary: (() -> Unit)? = null,
    extra: (@Composable () -> Unit)? = null,
) {
    var menu by remember(t.id) { mutableStateOf(false) }
    val c = LocalMobileColors.current
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 60.dp)
            .combinedClickable(onClick = { if (a.selecting) a.toggle(t) else play() },
                onLongClick = { if (a.selecting) a.toggle(t) else menu = true }),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            Artwork(graph, t.cover, Modifier.size(46.dp), radius = 12)
            Column(Modifier.weight(1f).padding(start = 6.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(t.title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.Medium,
                    style = MaterialTheme.typography.bodyMedium)
                val source = when (t.raw.text("source")) {
                    "qqmusic" -> "QQ 音乐"; "applemusic" -> "Apple Music"; "opensubsonic" -> "Navidrome"; else -> ""
                }
                val subtitle = remember(t, c.muted, a.selecting) {
                    androidx.compose.ui.text.buildAnnotatedString {
                        val names = t.displayArtistNames()
                        names.forEachIndexed { index, name ->
                            if (index > 0) append(" / ")
                            if (a.selecting) append(name)
                            else withLink(LinkAnnotation.Clickable("artist-$index", linkInteractionListener = {
                                a.entity(t, "artist", name)
                            })) { append(name) }
                        }
                        val album = t.album.ifBlank { source }
                        if (album.isNotBlank()) {
                            if (names.isNotEmpty()) append(" · ")
                            append(album)
                        }
                        if (t.specification().isNotBlank()) {
                            pushStyle(androidx.compose.ui.text.SpanStyle(color = c.muted, fontFeatureSettings = "'tnum'"))
                            append(" · ${t.specification()}"); pop()
                        }
                    }
                }
                Text(subtitle, style = MaterialTheme.typography.labelSmall, color = c.secondary,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            extra?.invoke()
            if (a.selecting) Checkbox(t.id in a.selection, { a.toggle(t) })
            else {
                LikeIcon(t, a)
                MobileIcon(Icons.Rounded.MoreHoriz, "歌曲操作") { menu = true }
            }
        }
        HorizontalDivider(color = c.line)
    }
    if (menu) MobileSheet("歌曲操作", { menu = false }) {
        TrackActions(graph, t, a, { menu = false }, removeFromPlaylist, cacheInLibrary = cacheInLibrary)
    }
}

@Composable
internal fun TrackActions(
    graph: AppGraph, t: Track, a: Actions, close: () -> Unit,
    removeFromPlaylist: (() -> Unit)? = null, cacheInLibrary: (() -> Unit)? = null, onNavigate: () -> Unit = {},
) {
    var adding by remember { mutableStateOf(false) }
    MobileRow(if (t.id in a.favorites) "取消喜欢" else "加入我喜欢", icon = Icons.Rounded.FavoriteBorder) {
        a.favorite(t); close()
    }
    MobileRow("下一首播放", icon = Icons.Rounded.SkipNext) {
        a.run { appendSelection(graph, listOf(t), true); close() }
    }
    MobileRow("加入播放队列", icon = Icons.AutoMirrored.Rounded.QueueMusic) {
        a.run { appendSelection(graph, listOf(t), false); close() }
    }
    MobileRow("添加到歌单", icon = Icons.Rounded.PlaylistAdd) { adding = !adding }
    if (adding) {
        val lists = rememberPage(graph, "playlists")
        Loading(lists)
        val editable = lists.value.rows().filter { row ->
            row.isNull("smart_query") && row.child("sync").text("mode") != "read_only"
        }
        editable.forEach { row ->
            MobileRow(row.text("name")) {
                a.run {
                    requireNotNull(graph.api.value).request("playlists/${pathId(row.text("id"))}/tracks", "POST", json("track_id" to t.id))
                    close()
                }
            }
        }
        if (!lists.busy && editable.isEmpty()) Notice("暂无可写入的歌单")
    }
    MobileRow("下载到本机", icon = Icons.Rounded.Download) {
        graph.downloads.enqueue(t); a.message = "已加入下载队列"; close()
    }
    if (cacheInLibrary != null) MobileRow("缓存入库", "保存到 Core 曲库", Icons.Rounded.CloudDownload) {
        close()
        cacheInLibrary()
    }
    MobileRow("歌曲资料", icon = Icons.Rounded.Info) {
        a.details(t); close(); onNavigate()
    }
    MobileRow("跨源同曲版本", icon = Icons.Rounded.Layers) {
        a.nav.open(Page("tracks", t.id, "跨源同曲版本", "library/tracks/${pathId(t.id)}/versions")); close(); onNavigate()
    }
    if (removeFromPlaylist != null) MobileRow("移出歌单", icon = Icons.Rounded.RemoveCircleOutline) {
        removeFromPlaylist(); close()
    }
}

private suspend fun appendSelection(graph: AppGraph, tracks: List<Track>, next: Boolean) {
    val zone = graph.runtime.selectedZone.value
    require(zone.isNotBlank() && zone != "offline") { "请选择一个 Core 播放设备" }
    requireNotNull(graph.api.value).request("zones/${pathId(zone)}/queue?view=state", "POST",
        json("track_ids" to org.json.JSONArray(tracks.map { it.id }), "play_next" to next))
}

@Composable
internal fun SelectionActions(graph: AppGraph, a: Actions) {
    val scope = rememberCoroutineScope()
    var menu by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    val enabled = !busy && a.selection.isNotEmpty()
    fun submit(message: String, action: suspend (List<Track>) -> Unit) {
        if (!enabled || busy) return
        val tracks = a.selectionOrder.mapNotNull { a.selection[it] }
        if (tracks.size != a.selection.size) {
            a.message = "列表已更新，请重新选择歌曲"
            return
        }
        busy = true
        menu = false
        scope.launch {
            try {
                action(tracks)
                a.message = message
                a.finishSelection()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                a.message = e.message ?: "操作失败"
            } finally { busy = false }
        }
    }
    TextButton({ submit("已播放所选歌曲") { graph.runtime.play(it) } }, enabled = enabled) {
        Text(if (busy) "处理中…" else "播放所选")
    }
    Box {
        TextButton({ menu = true }, enabled = enabled) { Text("更多") }
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem({ Text("下一首播放") }, { submit("已安排下一首播放") { appendSelection(graph, it, true) } })
            DropdownMenuItem({ Text("加入播放队列") }, { submit("已加入播放队列") { appendSelection(graph, it, false) } })
            DropdownMenuItem({ Text("添加到歌单") }, { menu = false; adding = true })
            DropdownMenuItem({ Text("下载所选") }, {
                submit("已加入下载队列") { tracks -> tracks.forEach { graph.downloads.enqueue(it) } }
            })
        }
    }
    if (adding) MobileSheet("添加到歌单", { adding = false }) {
        val lists = rememberPage(graph, "playlists")
        Loading(lists)
        val editable = lists.value.rows().filter { it.isNull("smart_query") && it.child("sync").text("mode") != "read_only" }
        if (!lists.busy && editable.isEmpty()) Notice("暂无可写入的歌单")
        editable.forEach { row ->
            MobileRow(row.text("name")) {
                adding = false
                submit("已添加到${row.text("name")}") { tracks ->
                    val api = requireNotNull(graph.api.value)
                    val route = "playlists/${pathId(row.text("id"))}/tracks"
                    for (track in tracks) {
                        if (graph.api.value !== api) throw CancellationException()
                        api.request(route, "POST", json("track_id" to track.id))
                    }
                }
            }
        }
    }
}
