@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp.ui
import androidx.compose.material.icons.rounded.Refresh
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest

import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.snapping.SnapPosition
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import org.json.JSONObject

internal fun recentRows(value: JSONObject) = value.rows("items")
    .filter { it.text("track_id").isNotBlank() }.distinctBy { it.text("track_id") }
    .map { JSONObject(it.toString()).put("id", it.text("track_id")) }

@Composable
internal fun RecentPage(graph: AppGraph, a: Actions) {
    val history = rememberPage(graph, "stats/history?limit=100")
    val rows = remember(history.value) { recentRows(history.value) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding=PaddingValues(horizontal=20.dp)) {
        item { Loading(history) }
        itemsIndexed(rows, key={ _, row -> row.text("id") }) { i, row ->
            TrackRow(graph, Track(row), a, { a.play(rows,i) })
        }
    }
}

private val washes = listOf(Color(0xFFC5EDF6), Color(0xFFE7DFFE), Color(0xFFFFDFC1),
    Color(0xFFD9ECCE), Color(0xFFFCE1E4), Color(0xFFD7E2FA))

@Composable
internal fun explorationPage(graph: AppGraph, limit: Int): PageData {
    val page = rememberPage(graph, "recommendations/explore?limit=$limit")
    val lifecycle = androidx.compose.ui.platform.LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(page, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            if (page.loadedRevision >= 0 && !page.busy) page.reload()
            snapshotFlow { if (!page.busy && page.error.isBlank()) page.revision else null }
                .collectLatest { ready ->
                    if (ready != null) {
                        delay(if (page.value.optBoolean("pending")) 4000L else 1800000L)
                        if (!page.busy) page.reload()
                    }
                }
        }
    }
    return page
}

@Composable
internal fun ExplorationRail(graph: AppGraph, a: Actions) {
    val prefs = androidx.compose.ui.platform.LocalContext.current.getSharedPreferences("home", 0)
    var limit by remember { mutableIntStateOf(prefs.getInt("explorationLimit", 40)) }
    DailyRail(graph, a, explorationPage(graph, limit), limit) { count ->
        limit = count
        prefs.edit().putInt("explorationLimit", count).apply()
    }
}

@Composable
internal fun DailyRail(graph: AppGraph, a: Actions, page: PageData = rememberPage(graph, "recommendations/daily"),
                       limit: Int? = null, onLimit: (Int) -> Unit = {}) {
    val c = LocalMobileColors.current
    val rows = remember(page.value) { page.value.rows("items").filter { it.optBoolean("available", true) } }
    var batch by androidx.compose.runtime.saveable.rememberSaveable(page.value.text("date")) { mutableIntStateOf(0) }
    val offset = batch * 3 % rows.size.coerceAtLeast(1)
    val queue = remember(rows, offset) { if (offset == 0) rows else rows.drop(offset) + rows.take(offset) }
    val reduced = LocalReducedMotion.current
    Column(verticalArrangement = Arrangement.spacedBy(11.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.clickable { a.nav.open(if (limit == null) Page("daily") else Page("explore", limit.toString())) }, verticalAlignment = Alignment.CenterVertically) {
                Text(if (limit == null) "今日推荐" else "歌曲探索", style = MaterialTheme.typography.titleLarge)
                Icon(MobileIcons.ChevR, null, Modifier.size(18.dp))
            }
            Spacer(Modifier.width(8.dp))
            if (rows.isNotEmpty()) {
                Row(Modifier.clip(PillShape).background(c.accent).clickable { a.play(queue) }
                    .padding(horizontal = 10.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Icon(MobileIcons.Play, null, Modifier.size(13.dp), tint = Color.White)
                    Text("播放全部", fontSize = 12.sp, color = Color.White)
                }
            }
            Spacer(Modifier.weight(1f))
            if (rows.size > 3) {
                Row(Modifier.clickable { batch++ }.padding(vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Icon(androidx.compose.material.icons.Icons.Rounded.Refresh, null, Modifier.size(16.dp), tint = c.secondary)
                    Text("换一批", fontSize = 12.sp, color = c.secondary)
                }
            }
        }
        if (limit != null) {
            var expanded by remember { mutableStateOf(false) }
            Box {
                Text("每天 $limit 首 ▾", Modifier.clickable { expanded = true }.padding(vertical = 6.dp),
                    color = c.secondary, fontSize = 13.sp)
                DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                    for (count in listOf(20, 40, 60, 80, 100)) {
                        DropdownMenuItem(text = { Text("每天 $count 首") }, onClick = {
                            expanded = false
                            onLimit(count)
                        })
                    }
                }
            }
        }
        if (rows.isEmpty()) {
            Loading(page)
            if (page.value.optBoolean("pending") && page.error.isBlank()) Notice("正在选曲…")
            else if (!page.busy && page.error.isBlank()) Notice("暂无可用曲目")
        } else {
            androidx.compose.animation.Crossfade(targetState = offset,
                animationSpec = androidx.compose.animation.core.tween(if (reduced) 0 else 260), label = "daily") { start ->
                val batchRows = remember(rows, start) { if (start == offset) queue else rows.drop(start) + rows.take(start) }
                key(start) {
                    val rail = rememberLazyListState()
                    BoxWithConstraints(Modifier.fillMaxWidth()) {
                        val columns = when {
                            maxWidth >= 900.dp -> 3
                            maxWidth >= 600.dp -> 2
                            else -> 1
                        }.coerceAtMost(rows.size)
                        val width = if (columns == 1 && rows.size > 1 && maxWidth >= 340.dp) maxWidth - 26.dp
                            else (maxWidth - 12.dp * (columns - 1)) / columns
                        LazyRow(state = rail, horizontalArrangement = Arrangement.spacedBy(12.dp),
                            flingBehavior = rememberSnapFlingBehavior(rail, SnapPosition.Start)) {
                            itemsIndexed(batchRows.take(3), key = { _, row -> row.text("id") }) { index, row ->
                                val track = remember(row) { Track(row) }
                                val reason = page.value.child("reasons").text(track.id)
                                val wash = washes[(start + index) % washes.size]
                                val base = if (c.dark) Color(0xFF101726) else Color.White
                                val ink = if (c.dark) Color.White else Color(0xFF162234)
                                var menu by remember { mutableStateOf(false) }
                                Box(Modifier.width(width).height(126.dp).clip(RoundedCornerShape(17.dp))
                                    .background(base).background(Brush.linearGradient(listOf(
                                        wash.copy(alpha = if (c.dark) .26f else 1f), wash.copy(alpha = if (c.dark) .10f else .38f))))
                                    .combinedClickable(onClick = { if (a.selecting) a.toggle(track) else a.play(batchRows, index) },
                                        onLongClick = { menu = true })) {
                                    Row(Modifier.fillMaxSize().padding(start = 14.dp, end = 41.dp),
                                        verticalAlignment = Alignment.CenterVertically) {
                                        val art = if (width < 306.dp) 68.dp else 86.dp
                                        Box(Modifier.width(art + 29.dp)) {
                                            Box(Modifier.offset(x = 18.dp).size(art - 2.dp).align(Alignment.CenterStart)
                                                .clip(CircleShape).background(Brush.sweepGradient(listOf(
                                                    Color.Black, Color.DarkGray, Color.Black, Color.Gray, Color.Black))))
                                            Artwork(graph, track.cover, Modifier.size(art), radius = 9, identity = track.id)
                                        }
                                        Column {
                                            Text(track.title, color = ink, maxLines = 1, overflow = TextOverflow.Ellipsis,
                                                fontSize = 17.sp, fontWeight = FontWeight.Bold)
                                            Text(track.artist, color = ink.copy(alpha = .76f), fontSize = 13.sp,
                                                maxLines = 1, overflow = TextOverflow.Ellipsis)
                                            if (reason.isNotBlank()) {
                                                Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                                                    Icon(MobileIcons.Wave, null, Modifier.size(14.dp), tint = ink.copy(alpha = .72f))
                                                    Text(reason, Modifier.padding(start = 4.dp), color = ink.copy(alpha = .72f),
                                                        fontSize = 11.sp, lineHeight = 14.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                                }
                                            }
                                        }
                                    }
                                    Box(Modifier.align(Alignment.TopEnd)) { LikeIcon(track, a) }
                                    Icon(MobileIcons.Play, "播放", Modifier.align(Alignment.BottomEnd).padding(10.dp)
                                        .size(29.dp).background(Color.White, CircleShape).padding(7.dp), tint = Color(0xFF162234))
                                }
                                if (menu) MobileSheet("歌曲操作", { menu = false }) {
                                    TrackActions(graph, track, a, { menu = false })
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
