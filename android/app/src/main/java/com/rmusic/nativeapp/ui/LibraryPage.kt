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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.*
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.rmusic.core.*
import com.rmusic.nativeapp.*
import kotlinx.coroutines.*
import org.json.JSONObject

internal val sorts =
    listOf(
        "default" to "默认顺序",
        "title" to "曲名",
        "artist" to "艺术家",
        "release_new" to "最新发行",
        "release_old" to "最早发行",
        "plays" to "聆听次数",
        "duration" to "时长",
    )

@Composable
fun LibraryPage(graph: AppGraph, a: Actions, page: Page) {
    var tab by rememberSaveable(page.path) { mutableStateOf(page.path.ifBlank { "albums" }) }
    var sort by remember { mutableStateOf("default") }
    var storage by remember { mutableStateOf("owned") }
    var focus by remember { mutableStateOf<Map<String, String>>(emptyMap()) }
    var played by remember { mutableStateOf("") }
    var sheet by remember { mutableStateOf("") }
    if (page.kind == "favorites") {
        val favorites = rememberPage(graph, "favorites")
        val trackIds = favorites.value.optJSONArray("track_ids")
        val id = favorites.value.text("id")
        if (id.isNotBlank() && (trackIds?.length() ?: 0) > 0) TracksPage(graph, a, Page("tracks", id, "我喜欢", "playlists/${pathId(id)}/tracks"))
        else Column(Modifier.padding(20.dp)) {
            Loading(favorites)
            if (!favorites.busy && (trackIds?.length() ?: 0) == 0) Notice("还没有喜欢的歌曲")
        }
        return
    }
    Column(Modifier.fillMaxSize().padding(horizontal = 20.dp)) {
        StudioTabs(tab, listOf("albums" to "专辑", "artists" to "艺人", "tracks" to "歌曲", "folders" to "文件夹", "organize" to "整理"),
            change = { tab = it; a.selecting = false; a.selection = emptyMap() })
        if (tab != "organize") Row(Modifier.fillMaxWidth().padding(bottom = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            PillAction("排序", Icons.Rounded.Sort) { sheet = "sort" }
            PillAction("筛选", Icons.Rounded.FilterList, active = storage != "owned" || played.isNotBlank() || focus.isNotEmpty()) {
                sheet = "filter"
            }
        }
        val filter = "storage=$storage&listening=$played" + focusSuffix(focus)
        key(tab, filter, sort) {
            when (tab) {
                "tracks" -> PagedTracks(graph, a, "library/tracks?sort=$sort&$filter")
                "albums" -> EntityList(graph, a, "library/albums?sort=$sort&$filter", "album")
                "artists" -> EntityList(graph, a, "library/artists?sort=$sort&$filter", "artist")
                "folders" -> LibraryFolders(graph, a, "", storage)
                "organize" -> GlassPanel {
                    MobileRow("未归属曲目核对", "查看缺少明确专辑资料的歌曲", Icons.Rounded.LibraryMusic) {
                        a.nav.open(Page("tracks", name = "未归属曲目", path = "library/tracks?storage=$storage&album_status=unassigned"))
                    }
                    MobileRow("演职员", icon = Icons.Rounded.PeopleOutline) { a.nav.open(Page("credits", path = storage)) }
                    MobileRow("作品", icon = Icons.Rounded.MusicNote) { a.nav.open(Page("works", path = storage)) }
                    if (graph.api.value?.session?.admin == true)
                        MobileRow("合并建议", icon = Icons.Rounded.MergeType) { a.nav.open(Page("merge-suggestions")) }
                }
            }
        }
    }
    if (sheet == "sort") MobileSheet("排序方式", { sheet = "" }) {
        sorts.forEach { (id, title) -> MobileRow(title, if (sort == id) "当前选择" else "") { sort = id; sheet = "" } }
    }
    if (sheet == "filter") MobileSheet("筛选曲库", { sheet = "" }) {
        Text("曲库范围")
        StudioTabs(storage, listOf("owned" to "全部本地", "local" to "目录", "cache" to "缓存"), change = { storage = it })
        Text("聆听历史")
        StudioTabs(played, listOf("" to "全部", "played" to "听过", "unplayed" to "未听过"), change = { played = it })
        LibraryFocusControls(graph, "storage=$storage&listening=$played" + focusSuffix(focus), focus) { focus = it }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton({ storage = "owned"; played = ""; focus = emptyMap() }) { Text("重置") }
            Button({ sheet = "" }) { Text("完成") }
        }
    }
}

@Composable
internal fun LibraryFolders(graph: AppGraph, a: Actions, folder: String, storage: String) {
    val data = rememberPage(graph, "library/folders?storage=$storage&folder=${pathId(folder)}")
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp + LocalDockInset.current)) {
        item { Loading(data) }
        if (folder.isNotBlank()) item {
            MobileRow("此文件夹的歌曲", icon = Icons.Rounded.LibraryMusic) {
                a.nav.open(Page("tracks", name = "文件夹歌曲", path = "library/tracks?storage=$storage&folder=${pathId(folder)}"))
            }
        }
        items(data.value.rows(), key = { it.text("path") }) { row ->
            MobileRow(row.text("name"), "${row.optInt("track_count")} 首", Icons.Rounded.FolderOpen) {
                a.nav.open(Page("folder", row.text("path"), row.text("name"), storage))
            }
        }
        if (folder.isBlank() && !data.busy && data.error.isBlank() && data.value.rows().isEmpty())
            item { Notice("曲库没有已扫描的文件夹") }
    }
}

@Composable
fun PagedTracks(graph: AppGraph, a: Actions, path: String) {
    var rows by remember(path) { mutableStateOf<List<JSONObject>>(emptyList()) }
    LaunchedEffect(path) { a.finishSelection() }
    val rowOrder = remember(rows) { rows.map { it.text("id") }.distinct() }
    LaunchedEffect(rowOrder) {
        if (a.selecting) {
            a.selectionOrder = rowOrder
            a.selection = a.selection.filterKeys(rowOrder.toSet()::contains)
        }
    }
    var total by remember(path) { mutableIntStateOf(0) }
    var offset by remember(path) { mutableIntStateOf(0) }
    var error by remember(path) { mutableStateOf("") }
    var busy by remember(path) { mutableStateOf(true) }
    var revision by remember(path) { mutableIntStateOf(0) }
    val coreRevision = if (path.startsWith("playlists/")) graph.runtime.collectionRevision.collectAsStateWithLifecycle().value else 0L
    var loadedCoreRevision by remember(path) { mutableLongStateOf(coreRevision) }
    LaunchedEffect(path, offset, revision, coreRevision) {
        if (loadedCoreRevision != coreRevision && offset > 0) {
            offset = 0
            return@LaunchedEffect
        }
        busy = true
        val uri = "$path${if('?' in path)'&' else '?'}limit=50&offset=$offset"
        fun trackRows(data: JSONObject) = data.rows().ifEmpty { data.rows("versions") }
            .map { it.optJSONObject("track") ?: it }
        try {
            if (offset == 0 && rows.isEmpty())
                graph.repository.cached(uri)?.let {
                    rows = trackRows(it)
                    total = it.optInt("total", rows.size)
                }
            val data = graph.repository.refresh(uri)
            val next = trackRows(data)
            val combined = if (offset == 0) next else rows + next
            rows =
                if (path.startsWith("playlists/")) combined
                else combined.distinctBy { it.text("id") }
            total = data.optInt("total", rows.size)
            loadedCoreRevision = coreRevision
            error = ""
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            error = e.message ?: "加载失败"
        } finally {
            busy = false
        }
    }
    LazyColumn(
        verticalArrangement = Arrangement.spacedBy(6.dp),
        contentPadding = PaddingValues(bottom = 22.dp + LocalDockInset.current),
    ) {
        item {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                TextButton({
                    if (a.selecting) a.finishSelection()
                    else {
                        a.selectionOrder = rowOrder
                        a.selecting = true
                    }
                }) {
                    Text(if (a.selecting) "取消" else "多选")
                }
                if (a.selecting)
                    TextButton({ a.selection = rows.map(::Track).associateBy { it.id } }) {
                        Text("全选已加载")
                    }
                Text(
                    "$total 首",
                    Modifier.weight(1f),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (!a.selecting) TextButton({ a.run { graph.runtime.playAll(path) } }, enabled = rows.isNotEmpty()) {
                    Icon(Icons.Rounded.PlayArrow, null)
                    Text("播放全部")
                }
            }
        }
        if (busy && rows.isEmpty()) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
        itemsIndexed(rows, key = { i, v -> "${v.text("id")}:$i" }) { i, v ->
            TrackRow(
                graph,
                Track(v),
                a,
                {
                    if (path.startsWith("playlists/")) {
                        val id = v.text("id")
                        val occurrence = rows.take(i).count { it.text("id") == id }
                        a.run { graph.runtime.playAll(path, id, occurrence) }
                    } else a.play(rows, i)
                },
                removeFromPlaylist =
                    if (path.startsWith("playlists/")) {
                        {
                            a.run {
                                graph.api.value!!.request(
                                    path.substringBefore('?'),
                                    "POST",
                                    json("track_id" to v.text("id"), "remove" to true),
                                )
                                offset = 0
                                revision++
                                a.message = "已移出播放列表"
                            }
                        }
                    } else null,
            )
        }
        if (error.isNotBlank()) item { TextButton({ revision++ }) { Text("$error · 重试") } }
        if (busy && offset > 0) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
        if (rows.size < total && rows.size > offset && !busy && error.isBlank())
            item {
                LaunchedEffect(offset) { offset = rows.size }
                Notice("加载更多…")
            }
        if (rows.isEmpty() && !busy && error.isBlank()) item { Notice("这里还没有歌曲") }
    }
}

@Composable
fun TracksPage(graph: AppGraph, a: Actions, p: Page) {
    Column(Modifier.fillMaxSize().padding(horizontal = 22.dp)) {
        if (p.path.contains("/versions")) VersionsPage(graph, a, p.id)
        else PagedTracks(graph, a, p.path)
    }
}

@Composable
fun EntityList(graph: AppGraph, a: Actions, path: String, kind: String) {
    var offset by remember(path) { mutableIntStateOf(0) }
    var rows by remember(path) { mutableStateOf<List<JSONObject>>(emptyList()) }
    var total by remember(path) { mutableIntStateOf(0) }
    val data = rememberPage(graph, "$path&limit=50&offset=$offset")
    LaunchedEffect(data.value) {
        if (data.value.has("items")) {
            rows =
                if (offset == 0) data.value.rows()
                else (rows + data.value.rows()).distinctBy { it.text("id") }
            total = data.value.optInt("total", rows.size)
        }
    }
    LazyColumn(contentPadding = PaddingValues(bottom = 20.dp + LocalDockInset.current)) {
        item { Loading(data) }
        if (kind == "album") {
            items(rows.chunked(2), key = { it.first().text("id") }) { pair ->
                Row(Modifier.fillMaxWidth().padding(bottom = 14.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    pair.forEach { album ->
                        val open = { a.nav.open(Page("album", album.text("id"), album.text("title"))) }
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                            Artwork(graph, album.text("cover_url"), Modifier.fillMaxWidth().aspectRatio(1f).clickable(onClick = open), radius = 16)
                            Text(album.text("title"), Modifier.clickable(onClick = open), style = MaterialTheme.typography.titleMedium, maxLines = 2)
                            AlbumArtistLabel(album, a)
                        }
                    }
                    if (pair.size == 1) Spacer(Modifier.weight(1f))
                }
            }
        } else {
        items(rows, key = { it.text("id") }) { v ->
            ListItem(
                headlineContent = { Text(v.text("title", v.text("name"))) },
                supportingContent = {
                    Text(v.text("artist", "${v.optInt("track_count",v.optInt("count"))} 首"))
                },
                leadingContent = {
                    Artwork(
                        graph,
                        if (kind == "artist") v.text("image_url") else v.text("cover_url"),
                        Modifier.size(64.dp),
                        kind == "artist",
                    )
                },
                colors =
                    ListItemDefaults.colors(
                        containerColor = androidx.compose.ui.graphics.Color.Transparent
                    ),
                modifier =
                    Modifier.clip(RoundedCornerShape(16.dp)).clickable {
                        a.nav.open(Page(kind, v.text("id"), v.text("title", v.text("name"))))
                    },
            )
        }
        }
        if (rows.size < total && rows.size > offset && !data.busy && data.error.isBlank())
            item {
                LaunchedEffect(offset) { offset = rows.size }
                Notice("加载更多…")
            }
    }
}

@Composable
private fun VersionsPage(graph: AppGraph, a: Actions, anchor: String) {
    val path = "library/tracks/${pathId(anchor)}/versions"
    val page = rememberPage(graph, path)
    val preferred = page.value.child("preferred")
    val rows = page.value.rows()
    val c = LocalMobileColors.current
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item { Loading(page) }
        items(rows, key = { it.child("track").text("id") }) { row ->
            val track = Track(row.child("track"))
            GlassPanel {
                TrackRow(graph, track, a, { a.play(listOf(track.raw)) })
                val caption = if (preferred.text("track_id") == track.id) "当前首选版本" else "设为首选版本"
                if (page.value.optBoolean("identity_resolved") && row.optBoolean("same_recording") && !row.optBoolean("transient"))
                    TextButton({ a.run {
                        requireNotNull(graph.api.value).request(path, "PUT", json(
                            "track_id" to track.id, "expected_revision" to preferred.optLong("revision"),
                        ))
                        page.reload()
                    } }, enabled = preferred.text("track_id") != track.id) { Text(caption) }
                Text(track.specification(false), color = c.muted, style = Tabular)
            }
        }
        val other = page.value.rows("other_recordings")
        if (other.isNotEmpty()) item { Section("其他录音") }
        items(other, key = { it.text("id") }) { row ->
            val track = Track(row)
            TrackRow(graph, track, a, { a.play(listOf(row)) })
        }
        if (!page.busy && page.error.isBlank() && rows.isEmpty()) item { Notice("暂无其他版本") }
    }
}
