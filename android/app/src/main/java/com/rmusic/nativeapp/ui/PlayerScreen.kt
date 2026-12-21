@file:OptIn(
    androidx.media3.common.util.UnstableApi::class,
    androidx.compose.material3.ExperimentalMaterial3Api::class,
)
package com.rmusic.nativeapp.ui

import android.os.SystemClock
import androidx.compose.ui.platform.testTag
import androidx.activity.compose.BackHandler
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateOffsetAsState
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.*
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.*
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.lifecycle.compose.currentStateAsState
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import com.rmusic.nativeapp.playback.PlaybackSampleElapsed
import com.rmusic.nativeapp.playback.Playing
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.filter
import org.json.JSONArray
import org.json.JSONObject

@Composable
internal fun selectedPlaybackZone(graph: AppGraph): JSONObject {
    val zones by graph.runtime.zones.collectAsStateWithLifecycle()
    val id by graph.runtime.selectedZone.collectAsStateWithLifecycle()
    return zones.firstOrNull { it.text("id") == id } ?: remember { JSONObject() }
}

internal fun JSONObject.local(graph: AppGraph) = text("endpoint_id") == graph.preferences.endpointId || text("id") == "offline"
internal fun JSONObject.queueCount() = optInt("queue_length", optJSONArray("queue")?.length() ?: 0)
@Composable
internal fun JSONObject.playbackName(graph: AppGraph): String {
    val labels by graph.runtime.outputLabels.collectAsStateWithLifecycle()
    val name = labels[text("endpoint_id")] ?: text("name", if (local(graph)) "音频输出" else "选择播放设备")
    return if (local(graph)) "$name · 本机" else name
}
internal fun JSONObject.track(graph: AppGraph, local: Playing): Track? =
    (if (local(graph)) local.track else null) ?: optJSONObject("track")?.let(::Track)

private fun JSONObject.activeDownload() = optJSONObject("preparing")?.takeIf { it.text("status") == "downloading" }

private fun JSONObject.downloadProgress(): Float? = optLong("total_bytes").takeIf { it > 0 }?.let { total ->
    (optLong("downloaded_bytes").toDouble() / total).coerceIn(0.0, 1.0).toFloat()
}

private fun JSONObject.downloadLabel() = downloadProgress()?.let { "正在完整下载 ${(it * 100).toInt()}%" } ?: "正在完整下载…"

@Composable
internal fun MiniPlayer(
    graph: AppGraph, a: Actions, open: () -> Unit, queue: () -> Unit, outputs: () -> Unit,
) {
    val state by graph.runtime.state.collectAsStateWithLifecycle()
    val endpoints by graph.runtime.outputEndpoints.collectAsStateWithLifecycle()
    val zone = selectedPlaybackZone(graph)
    val song = zone.track(graph, state)
    val download = zone.activeDownload()
    val c = LocalMobileColors.current
    val playing = if (zone.local(graph)) state.playing || state.buffering else zone.text("status") == "playing"
    val position = if (zone.local(graph)) state.position else zone.optDouble("position", 0.0)
    val progress = if (download != null) download.downloadProgress() ?: 0f
        else (position / (song?.duration ?: 1.0).coerceAtLeast(1.0)).toFloat().coerceIn(0f, 1f)
    val shape = RoundedCornerShape(20.dp)
    Box(Modifier.fillMaxWidth().height(60.dp).testTag("coast-mini").shadow(7.dp, shape).clip(shape)
        .background(c.glass.copy(alpha = 1f)).border(1.dp, c.line, shape)) {
        Row(Modifier.fillMaxSize().clickable(onClick = open).padding(start = 8.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            if (song != null && (download == null || download.text("track_id") == song.id))
                Artwork(graph, song.cover, Modifier.size(44.dp), retainWhileLoading = true)
            else Icon(MobileIcons.Speaker, null, Modifier.size(24.dp).padding(start = 4.dp), c.secondary)
            Column(Modifier.weight(1f).padding(start = 7.dp)) {
                PlaybackTitle(download?.text("title") ?: song?.title ?: "未播放", MaterialTheme.typography.labelLarge)
                val subtitle = download?.downloadLabel()
                    ?: song?.let {
                        val format = if (zone.local(graph) && state.track?.id == it.id)
                            playbackResolution(graph.runtime.signalPath(state), it)
                        else remoteOutputReport(zone, endpoints[zone.text("endpoint_id")], it.id)?.formatLabel(it).orEmpty()
                        listOf(it.artist, format).filter(String::isNotBlank).joinToString(" · ")
                    }
                    ?: zone.playbackName(graph)
                Text(subtitle,
                    style = Tabular.merge(MaterialTheme.typography.labelSmall), color = c.secondary,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (download != null) {
                MobileIcon(Icons.Rounded.Stop, "取消完整下载", soft = true) { a.run { graph.runtime.control("stop") } }
            } else if (song != null) {
                LikeIcon(song, a)
                MobileIcon(if (playing) MobileIcons.Pause else MobileIcons.Play,
                    if (playing) "暂停" else "播放", soft = true) {
                    a.run { graph.runtime.control(if (playing) "pause" else "play") }
                }
            }
            MobileIcon(MobileIcons.Speaker, "选择播放设备", onClick = outputs)
            MobileIcon(MobileIcons.Queue, "播放队列", onClick = queue)
        }
        Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = 14.dp)
            .height(2.dp).clip(PillShape).background(c.line)) {
            Box(Modifier.fillMaxWidth(progress).fillMaxHeight().background(c.accent))
        }
    }
}

@Composable
internal fun LikeIcon(song: Track, a: Actions) {
    val liked = song.id in a.favorites
    val reduced = LocalReducedMotion.current
    val pulse = remember(song.id) { Animatable(1f) }
    var wasLiked by remember(song.id) { mutableStateOf(liked) }
    LaunchedEffect(liked, reduced) {
        val justLiked = liked && !wasLiked
        wasLiked = liked
        if (justLiked && !reduced) {
            pulse.animateTo(1.24f, tween(140, easing = MobileEase))
            pulse.animateTo(1f, tween(180, easing = MobileEase))
        } else pulse.snapTo(1f)
    }
    MobileIcon(if (liked) MobileIcons.HeartFill else MobileIcons.Heart,
        if (liked) "取消喜欢" else "喜欢",
        modifier = Modifier.graphicsLayer { scaleX = pulse.value; scaleY = pulse.value },
        tintOverride = LocalMobileColors.current.danger.takeIf { liked }) { a.favorite(song) }
}

@Composable
fun PlayerScreen(graph: AppGraph, a: Actions, close: () -> Unit, details: () -> Unit = close) {
    val zone = selectedPlaybackZone(graph)
    val engine by graph.runtime.state.collectAsStateWithLifecycle()
    val endpoints by graph.runtime.outputEndpoints.collectAsStateWithLifecycle()
    val download = zone.activeDownload()
    val track = zone.track(graph, engine)
    val isLocal = zone.local(graph)
    val playing = download == null && (if (isLocal) engine.playing else zone.text("status") == "playing")
    val buffering = isLocal && engine.buffering
    val position = if (isLocal) engine.position else zone.optDouble("position", 0.0)
    val c = LocalMobileColors.current
    val reduced = LocalReducedMotion.current
    val pager = rememberPagerState { 2 }
    val lyricClock = remember(zone.text("id"), zone.text("playback_id"), track?.id) { LyricClock() }
    val scope = rememberCoroutineScope()
    var sheet by rememberSaveable { mutableStateOf("") }
    var signalOpen by remember(zone.text("id"), track?.id) { mutableStateOf(false) }
    var vinyl by remember { mutableStateOf(graph.preferences.vinylPlayer) }
    val repeat = zone.text("repeat", "off")
    val zoneId = zone.text("id")
    var changingMode by remember(zoneId) { mutableStateOf(false) }
    val canChangeMode = zoneId.isNotBlank() && zoneId != "offline" && !changingMode
    fun changeMode(change: JSONObject) {
        changingMode = true
        a.run {
            try { graph.runtime.setPlaybackMode(zoneId, change) }
            finally { changingMode = false }
        }
    }
    var lyricOffset by remember { mutableIntStateOf(graph.preferences.lyricOffset) }
    var lyricSize by remember { mutableIntStateOf(graph.preferences.lyricSize) }
    val lyricPath = track?.let { "library/tracks/${pathId(it.id)}/lyrics" }
    val lyric = lyricPath?.let { rememberPage(graph, it) }
    var savingLyric by remember(lyricPath) { mutableStateOf(false) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    if (track != null && lyric != null) LaunchedEffect(track.id, lifecycle) {
        var firstStart = true
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            // SharedFlow drops selection changes while the screen is stopped.
            if (!firstStart && lyric.loadedRevision >= 0 && !savingLyric) lyric.reload()
            firstStart = false
            graph.runtime.lyricSelections.collect { if ((it.isEmpty() || it == track.id) && !savingLyric) lyric.reload() }
        }
    }
    if (track != null && lyric != null && lyricPath != null) LaunchedEffect(lyric, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            graph.runtime.lyricAvailable.filter { it.isEmpty() || it == track.id }.collectLatest {
                val api = graph.api.value ?: return@collectLatest
                val revision = lyric.revision
                delay(120)
                snapshotFlow { lyric.busy }.first { !it }
                if (revision != lyric.revision || savingLyric) return@collectLatest
                val previous = lyric.value
                if (previous.child("selection").text("source").isNotBlank()) return@collectLatest
                try {
                    val next = api.request("$lyricPath?cached_only=true")
                    val better = withContext(Dispatchers.Default) {
                        Lyrics.isUpgrade(previous, next, (track.duration * 1000).toLong())
                    }
                    if (better && graph.api.value === api && !savingLyric && revision == lyric.revision && previous === lyric.value) {
                        lyric.value = next
                        lyric.error = ""
                        graph.repository.storePage(api, lyricPath, next)
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    // Keep displaying the previous lyrics if Core went offline.
                }
            }
        }
    }
    val sampledAt = zone.optLong(PlaybackSampleElapsed,
        remember(zoneId, zone.optLong("updated_at")) { SystemClock.elapsedRealtime() })
    BackHandler(sheet.isBlank(), close)
    val palette = albumTones(graph, track?.cover.orEmpty(), AlbumTones(Color(0xff334b69), Color(0xff416476)))
    val tone by animateColorAsState(palette.first, tween(if (reduced) 0 else 800, easing = MobileEase), label = "stage atmosphere")
    val halo by animateColorAsState(palette.second, tween(if (reduced) 0 else 800, easing = MobileEase), label = "stage halo")
    val selectStage: (Int) -> Unit = { index ->
        scope.launch { if (reduced) pager.scrollToPage(index) else pager.animateScrollToPage(index, animationSpec = tween(320, easing = MobileEase)) }
    }
    BoxWithConstraints(Modifier.fillMaxSize().background(c.background).drawWithCache {
        val primaryOpacity = if (c.dark) .31f else .43f
        val secondaryOpacity = if (c.dark) .21f else .31f
        val left = Brush.radialGradient(listOf(Color.White.copy(alpha = primaryOpacity), Color.Transparent),
            Offset(size.width * .24f, size.height * .27f), size.width * .88f)
        val right = Brush.radialGradient(listOf(Color.White.copy(alpha = secondaryOpacity), Color.Transparent),
            Offset(size.width * .84f, size.height * .42f), size.width * .78f)
        onDrawBehind {
            drawRect(left, colorFilter = ColorFilter.tint(if (c.dark) tone else lerp(tone, Color.Black, .12f)))
            drawRect(right, colorFilter = ColorFilter.tint(if (c.dark) halo else lerp(halo, Color.Black, .09f)))
        }
    }.systemBarsPadding()) {
        val viewport = maxHeight
        val wide = maxWidth >= 600.dp && maxWidth > viewport
        val inset = if (maxWidth < 350.dp) 12.dp else 20.dp
        val sectionGap = if (wide) 6.dp else ((viewport - 640.dp) / 24).coerceIn(6.dp, 12.dp)
        val previewHeight = with(LocalDensity.current) { CoverLyricLineHeight.toDp() } * 3
        val header: @Composable () -> Unit = {
            Row(Modifier.fillMaxWidth().height(50.dp), horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically) {
                MobileIcon(MobileIcons.Down, "收起播放页", soft = true, onClick = close)
                Box(Modifier.clip(PillShape).background(c.pill).padding(3.dp)) {
                    val slot = 56.dp
                    Box(Modifier.width(slot).height(32.dp).graphicsLayer {
                        translationX = slot.toPx() * (pager.currentPage + pager.currentPageOffsetFraction).coerceIn(0f, 1f)
                    }.background(c.raised, PillShape))
                    Row {
                        listOf(if (vinyl) "唱片" else "封面", "歌词").forEachIndexed { index, label ->
                            Box(Modifier.width(slot).height(32.dp).clip(PillShape).clickable { selectStage(index) },
                                contentAlignment = Alignment.Center) {
                                Text(label, style = MaterialTheme.typography.labelMedium,
                                    color = if (pager.currentPage == index) c.text else c.secondary)
                            }
                        }
                    }
                }
                MobileIcon(MobileIcons.More, "歌曲操作", soft = true, enabled = track != null) { sheet = "menu" }
            }
        }
        val stage: @Composable () -> Unit = {
            if (track == null) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                        if (download != null) SmallCaption("${download.downloadLabel()} · ${download.text("title")}")
                        else {
                            Notice("播放队列为空")
                            TextButton({ sheet = "outputs" }) { Text("选择播放设备") }
                        }
                    }
                }
            } else if (lyric != null) {
                val active = pager.currentPage
                val document = lyric.value
                val rendered by key(track.id) {
                    produceState(emptyList<LyricLine>() to 0, document, track.duration) {
                        value = withContext(Dispatchers.Default) {
                            Lyrics.document(document, (track.duration * 1000).toLong()) to document.optInt("offset_ms")
                        }
                    }
                }
                val (lines, documentOffset) = rendered
                val offset = lyricOffset + documentOffset
                val reading = rememberLyricReading(lines, position, playing, offset, lyricClock, sampledAt,
                    wordFrames = !reduced, localPosition = if (isLocal) ({ graph.runtime.position() }) else null)
                val readingLyrics = active == 1 && !pager.isScrollInProgress
                HorizontalPager(pager, Modifier.fillMaxSize(), userScrollEnabled = active == 1,
                    beyondViewportPageCount = if (active == 1) 1 else 0,
                    verticalAlignment = Alignment.CenterVertically, key = { it }) { page ->
                    when (page) {
                        0 -> ArtworkStage(graph, track, playing && active == 0, vinyl,
                            if (readingLyrics) emptyList() else lines, reading,
                            close = close, skip = { next ->
                                if (zoneId != "offline") a.run { graph.runtime.control(if (next) "next" else "previous") }
                            }) { selectStage(1) }
                        1 -> key(track.id) {
                            LyricStage(lyric, graph, lines, reading, offset, lyricSize, { sheet = "lyrics" }) { time ->
                                a.run {
                                    graph.runtime.control("seek", json("position" to time))
                                    if (!isLocal) lyricClock.reset((time * 1000).toLong(), SystemClock.elapsedRealtime(), playing)
                                }
                            }
                        }
                    }
                }
            }
        }
        val controls: @Composable () -> Unit = {
            if (track != null) Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(sectionGap)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        PlaybackTitle(track.title, display(24, 29))
                        val subtitle = download?.let { "${it.downloadLabel()} · ${it.text("title")}" }
                            ?: listOf(track.artist, track.album).filter(String::isNotBlank).joinToString(" · ")
                        Text(subtitle,
                            color = c.secondary, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    LikeIcon(track, a)
                    MobileIcon(MobileIcons.Info, "歌曲资料", size = 48) { a.details(track); details() }
                }
                Column {
                    var drag by remember(track.id) { mutableStateOf<Float?>(null) }
                    val end = track.duration.toFloat().coerceAtLeast(1f)
                    Slider(drag ?: position.toFloat().coerceIn(0f, end), { drag = it }, valueRange = 0f..end, enabled = download == null,
                        onValueChangeFinished = {
                            drag?.let { value -> a.run {
                                graph.runtime.control("seek", json("position" to value.toDouble()))
                                if (!isLocal) lyricClock.reset((value * 1000).toLong(), SystemClock.elapsedRealtime(), playing)
                            } }
                            drag = null
                        },
                        modifier = Modifier.fillMaxWidth().height(29.dp),
                        thumb = { Box(Modifier.size(14.dp).background(c.text, CircleShape)) },
                        track = { slider ->
                            Canvas(Modifier.fillMaxWidth().height(14.dp)) {
                                val height = 4.dp.toPx()
                                val top = Offset(0f, center.y - height / 2f)
                                val ends = CornerRadius(height / 2f)
                                drawRoundRect(c.line, top, Size(size.width, height), ends)
                                val width = size.width * (slider.value / end).coerceIn(0f, 1f)
                                if (width > 0f) drawRoundRect(c.accent, top, Size(width, height), ends)
                            }
                        },
                    )
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text(duration(drag?.toDouble() ?: position), Modifier.weight(1f), style = Tabular, color = c.muted, fontSize = 12.sp)
                        Box {
                            var anchorWidth by remember { mutableIntStateOf(0) }
                            val density = LocalDensity.current
                            val cardWidth = minOf(328.dp, androidx.compose.ui.platform.LocalConfiguration.current.screenWidthDp.dp - 32.dp)
                            Row(Modifier.onSizeChanged { anchorWidth = it.width }.testTag("coast-signal").clip(PillShape).background(c.pill).clickable { signalOpen = true }.padding(horizontal = 9.dp, vertical = 5.dp),
                                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                                Icon(MobileIcons.Wave, null, Modifier.size(13.dp), c.accent)
                                val format = if (isLocal && engine.track?.id == track.id)
                                    signalFormat("", engine.output.optInt("rate"), 0)
                                else remoteOutputReport(zone, endpoints[zone.text("endpoint_id")], track.id)?.formatLabel(track).orEmpty()
                                Text(format.ifBlank { "信号路径" }, style = Tabular, color = c.secondary, fontSize = 11.sp,
                                    maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            DropdownMenu(expanded=signalOpen, onDismissRequest={ signalOpen=false },
                                offset = DpOffset((with(density) { anchorWidth.toDp() } - cardWidth) / 2, 6.dp),
                                modifier=Modifier.width(cardWidth).heightIn(max=366.dp), shape=RoundedCornerShape(22.dp),
                                containerColor=c.raised) {
                                val zones by graph.runtime.zones.collectAsStateWithLifecycle()
                                Column(Modifier.padding(horizontal=16.dp, vertical=8.dp)) {
                                    SignalPathCard(graph, track, zone, zones, endpoints, isLocal, engine)
                                }
                            }
                        }
                        Text("−${duration(track.duration - (drag?.toDouble() ?: position))}", Modifier.weight(1f), style = Tabular, color = c.muted, fontSize = 12.sp,
                            textAlign = androidx.compose.ui.text.style.TextAlign.End)
                    }
                }
                val action = when {
                    download != null -> Triple(Icons.Rounded.Stop, "取消完整下载", "stop")
                    playing || buffering -> Triple(MobileIcons.Pause, "暂停", "pause")
                    else -> Triple(MobileIcons.Play, "播放", "play")
                }
                PlayerTransport(action.first, action.second, canSkip = zoneId != "offline",
                    previous = { a.run { graph.runtime.control("previous") } },
                    play = { a.run { graph.runtime.control(action.third) } },
                    next = { a.run { graph.runtime.control("next") } })
                PlayerShortcuts(modes = {
                    MobileIcon(MobileIcons.Shuffle, "随机播放", size = 48, iconSize = 15,
                        accent = zone.optBoolean("shuffle"), enabled = canChangeMode) {
                        changeMode(json("shuffle" to !zone.optBoolean("shuffle")))
                    }
                    val repeatLabel = when (repeat) { "all" -> "列表"; "one" -> "单曲"; else -> "关闭" }
                    MobileIcon(if (repeat == "one") Icons.Rounded.RepeatOne else MobileIcons.Repeat, "循环：$repeatLabel",
                        size = 48, iconSize = 15, accent = repeat != "off", enabled = canChangeMode) {
                        changeMode(json("repeat" to when (repeat) { "all" -> "one"; "one" -> "off"; else -> "all" }))
                    }
                }, tools = {
                    MobileIcon(Icons.Rounded.SwapHoriz, "流转设备", soft = true, size = 48, enabled = zoneId != "offline") { sheet = "transfer" }
                    MobileIcon(MobileIcons.Moon, "睡眠定时", soft = true, size = 48) { sheet = "sleep" }
                    MobileIcon(Icons.AutoMirrored.Rounded.VolumeUp, "音量与声音设置", soft = true, size = 48) { sheet = "sound" }
                })
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Row(Modifier.weight(1f).heightIn(min = 48.dp).clip(PillShape).background(c.pill)
                        .clickable { sheet = "outputs" }.padding(horizontal = 14.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Icon(MobileIcons.Speaker, null, Modifier.size(16.dp), c.secondary)
                        Text(zone.playbackName(graph), Modifier.weight(1f),
                            maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium)
                    }
                    MobileIcon(MobileIcons.Queue, "播放队列", soft = true, size = 48) { sheet = "queue" }
                }
                if (isLocal && engine.error.isNotBlank()) Text(engine.error, color = c.danger, style = MaterialTheme.typography.labelSmall)
            }
        }
        PlayerLayout(
            viewport, wide, previewHeight, sectionGap,
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = inset),
            header, stage, controls,
        )
    }
    if (sheet.isNotBlank()) PlaybackSheet(sheet, graph, a, onNavigate = details, artworkMode = vinyl,
        onArtworkMode = { vinyl = it; graph.preferences.vinylPlayer = it },
        onLyricsChanged = { offset, size -> lyricOffset = offset; lyricSize = size },
        lyricDocument = lyric?.value, savingLyric = savingLyric,
        onSelectLyric = { source, recording ->
            if (lyricPath != null && lyric != null && !savingLyric) {
                savingLyric = true
                a.run {
                    try {
                        requireNotNull(graph.api.value).request(lyricPath, "PUT", json("source" to source, "recording" to recording))
                        lyric.reload()
                    } finally { savingLyric = false }
                }
            }
        },
    ) { sheet = "" }
}

private val CoverLyricLineHeight = 20.sp

@Composable
internal fun PlayerLayout(
    viewport: Dp,
    wide: Boolean,
    previewHeight: Dp,
    sectionGap: Dp,
    modifier: Modifier = Modifier,
    header: @Composable () -> Unit,
    stage: @Composable () -> Unit,
    controls: @Composable () -> Unit,
) {
    Layout(modifier = modifier, content = {
        Box { header() }
        Box { stage() }
        Box { controls() }
    }) { items, constraints ->
        val width = constraints.maxWidth
        val viewportHeight = viewport.roundToPx()
        val bottom = 12.dp.roundToPx()
        val between = 24.dp.roundToPx()
        val start = 4.dp.roundToPx()
        val stageWidth = if (wide) (width - between) / 2 else width
        val controlsWidth = if (wide) width - between - stageWidth else width
        val bar = items[0].measure(Constraints.fixedWidth(width))
        val deck = items[2].measure(Constraints.fixedWidth(controlsWidth))
        val gap = if (wide || deck.height == 0) 0 else sectionGap.roundToPx()
        val remaining = viewportHeight - bar.height - start - bottom - gap - (if (wide) 0 else deck.height)
        val artworkLimit = minOf(stageWidth, 292.dp.roundToPx())
        val lyricSpace = (previewHeight + 26.dp).roundToPx()
        val stageHeight = remaining.coerceIn(
            minOf(artworkLimit, 132.dp.roundToPx()) + lyricSpace,
            artworkLimit + lyricSpace,
        )
        val artwork = items[1].measure(Constraints.fixed(stageWidth, stageHeight))
        val stageTop = bar.height + start
        val controlsTop = if (wide) stageTop + (stageHeight - deck.height).coerceAtLeast(0) / 2
            else stageTop + stageHeight + gap + ((remaining - stageHeight).coerceAtLeast(0) / 3).coerceAtMost(20.dp.roundToPx())
        val height = maxOf(viewportHeight, stageTop + stageHeight + bottom, controlsTop + deck.height + bottom)
        layout(width, constraints.constrainHeight(height)) {
            bar.placeRelative(0, 0)
            artwork.placeRelative(0, stageTop)
            deck.placeRelative(if (wide) stageWidth + between else 0, controlsTop)
        }
    }
}

@Composable
internal fun PlayerTransport(
    icon: ImageVector,
    label: String,
    canSkip: Boolean,
    previous: () -> Unit,
    play: () -> Unit,
    next: () -> Unit,
    playButtonModifier: Modifier = Modifier,
) {
    Box(Modifier.fillMaxWidth().height(62.dp).padding(top = 4.dp), contentAlignment = Alignment.Center) {
        Row(horizontalArrangement = Arrangement.spacedBy(22.dp), verticalAlignment = Alignment.CenterVertically) {
            MobileIcon(MobileIcons.Prev, "上一首", size = 48, iconSize = 21, enabled = canSkip, onClick = previous)
            MobileIcon(icon, label, playButtonModifier, size = 58, iconSize = 26, inverse = true, onClick = play)
            MobileIcon(MobileIcons.Next, "下一首", size = 48, iconSize = 21, enabled = canSkip, onClick = next)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PlayerShortcuts(modes: @Composable RowScope.() -> Unit, tools: @Composable RowScope.() -> Unit) {
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween,
        verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(content = modes)
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), content = tools)
    }
}

@Composable
private fun ArtworkStage(
    graph: AppGraph, track: Track, playing: Boolean, vinyl: Boolean, lines: List<LyricLine>, reading: LyricReading,
    close: () -> Unit, skip: (Boolean) -> Unit, showLyrics: () -> Unit,
) {
    val reduced = LocalReducedMotion.current
    val scale = animateFloatAsState(if (playing || reduced) 1f else .93f,
        tween(if (reduced) 0 else 420, easing = MobileEase), label = "cover")
    val shift = remember { mutableStateOf(Offset.Zero) }
    var dragging by remember { mutableStateOf(false) }
    val translation = animateOffsetAsState(shift.value, if (dragging || reduced) snap() else
        spring(dampingRatio = .88f, stiffness = 460f), label = "return cover")
    val skipNow by rememberUpdatedState(skip)
    val collapse by rememberUpdatedState(close)
    val active = reading.active.intValue
    val start = (active - 1).coerceIn(0, (lines.size - 3).coerceAtLeast(0))
    val preview = key(track.id) { rememberLazyListState(initialFirstVisibleItemIndex = start) }
    if (lines.isNotEmpty()) FollowLyric(preview, start, 0f, true, reduced, lines)
    val lyricStyle = MaterialTheme.typography.labelMedium.copy(lineHeight = CoverLyricLineHeight, textAlign = TextAlign.Center)
    val rowHeight = with(LocalDensity.current) { lyricStyle.lineHeight.toDp() }
    val previewHeight = rowHeight * 3
    val colors = LocalMobileColors.current
    BoxWithConstraints(Modifier.fillMaxSize().padding(top = 16.dp), contentAlignment = Alignment.TopCenter) {
        val stage = minOf(if (vinyl) 322.dp else 288.dp, maxWidth, (maxHeight - previewHeight - 7.dp).coerceAtLeast(0.dp))
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(7.dp)) {
            Box(Modifier.size(stage)
                .graphicsLayer {
                    translationX = if (reduced) 0f else translation.value.x * .54f
                    translationY = if (reduced) 0f else translation.value.y.coerceAtLeast(0f) * .52f
                    rotationZ = translationX / size.width.coerceAtLeast(1f) * 3f
                }
                .testTag("coast-cover").pointerInput(track.id) {
                    detectDragGestures(onDragStart={ dragging = true },
                        onDragCancel={ dragging = false; shift.value = Offset.Zero },
                        onDragEnd={
                            val delta = shift.value
                            val x = kotlin.math.abs(delta.x)
                            val y = kotlin.math.abs(delta.y)
                            dragging = false
                            shift.value = Offset.Zero
                            if (x > y && x > 54.dp.toPx()) skipNow(delta.x < 0f)
                            else if (delta.y > x && delta.y > 66.dp.toPx()) collapse()
                        }) { change, delta -> change.consume(); shift.value += delta }
                }.clickable(onClickLabel="展开歌词", onClick=showLyrics)) {
                if (vinyl) VinylStage(graph, track, playing)
                else Artwork(graph, track.cover, Modifier.fillMaxSize()
                    .graphicsLayer { scaleX = scale.value; scaleY = scale.value }.shadow(16.dp, RoundedCornerShape(26.dp)),
                    radius = 26, identity = track.id, retainWhileLoading = true)
            }
            Column(Modifier.widthIn(max = 288.dp).fillMaxWidth().height(previewHeight)
                .clickable(onClick = showLyrics)
                .padding(horizontal = 12.dp), verticalArrangement = Arrangement.Center) {
                if (lines.isEmpty()) {
                    Text("歌词", Modifier.fillMaxWidth(), style = lyricStyle, textAlign = TextAlign.Center, color = colors.secondary)
                } else LazyColumn(Modifier.fillMaxWidth().height(rowHeight * 3), state = preview,
                    userScrollEnabled = false, verticalArrangement = Arrangement.Center) {
                    itemsIndexed(lines) { index, line ->
                        val row = Modifier.fillMaxWidth().height(rowHeight)
                        if (index == active && line.words.isNotEmpty() && !reduced) {
                            TimedLyricText(line, lyricStyle, reading.millis, rememberUpdatedState(LitLyricAlpha),
                                modifier = row, maxLines = 1)
                        } else Text(lyricLabel(line, index == active, reading), row, color = if (index == active) colors.text else colors.secondary,
                            style = lyricStyle, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

private fun List<LyricLine>.indexAt(millis: Long): Int {
    if (firstOrNull()?.millis?.let { it >= 0 } != true) return -1
    return binarySearchBy(millis, selector = LyricLine::millis).let { if (it >= 0) it else -it - 2 }
}

@Composable
private fun VinylStage(graph: AppGraph, track: Track, playing: Boolean) {
    val c = LocalMobileColors.current
    val reduced = LocalReducedMotion.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val angle = remember(track.id) { mutableFloatStateOf(0f) }
    LaunchedEffect(playing, reduced, track.id, lifecycle) {
        if (playing && !reduced) lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            val initial = angle.floatValue
            val start = withFrameNanos { it }
            while (isActive) withFrameNanos { angle.floatValue = (initial + (it - start) / 16_000_000_000.0 * 360).toFloat() % 360f }
        }
    }
    val arm by animateFloatAsState(if (playing) 12f else -18f, tween(if (reduced) 0 else 600, easing = MobileEase), label = "tonearm")
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        val edge = minOf(maxWidth, maxHeight).coerceAtLeast(0.dp)
        Box(Modifier.size(edge).clip(GlassShape).background(c.glass).border(1.dp, c.line, GlassShape), contentAlignment = Alignment.Center) {
            Box(Modifier.size(edge * .87f).graphicsLayer { rotationZ = angle.floatValue }.clip(CircleShape), contentAlignment = Alignment.Center) {
                Box(Modifier.fillMaxSize().drawWithCache {
                    val surface = Brush.linearGradient(listOf(Color(0xff141210), Color(0xff352f2b), Color(0xff100e0c)))
                    val groove = Stroke(.75.dp.toPx())
                    onDrawBehind {
                        drawCircle(surface)
                        for (i in 1..16) drawCircle(Color.White.copy(alpha = if (i % 2 == 0) .09f else .04f),
                            radius = size.minDimension * (.16f + i * .019f), style = groove)
                    }
                })
                Artwork(graph, track.cover, Modifier.size(edge * .50f), round = true, identity = track.id, retainWhileLoading = true)
                Box(Modifier.size(4.dp).background(Color(0xff16120f), CircleShape))
            }
            Box(Modifier.align(Alignment.TopEnd).padding(top = 12.dp, end = 15.dp).width(22.dp).height(edge / 2)
                .graphicsLayer { rotationZ = arm; transformOrigin = TransformOrigin(.5f, .1f) }) {
                Box(Modifier.align(Alignment.TopCenter).size(21.dp).background(c.subtle, CircleShape).border(1.dp, c.muted, CircleShape))
                Box(Modifier.align(Alignment.Center).width(4.dp).fillMaxHeight(.78f).background(c.secondary, CircleShape))
                Box(Modifier.align(Alignment.BottomCenter).width(12.dp).height(18.dp).background(c.accent, RoundedCornerShape(4.dp)))
            }
        }
    }
}

@Composable
private fun PlaybackTitle(title: String, style: TextStyle) {
    val lifecycle by LocalLifecycleOwner.current.lifecycle.currentStateAsState()
    val marquee = if (lifecycle.isAtLeast(Lifecycle.State.RESUMED) && !LocalReducedMotion.current)
        Modifier.basicMarquee(iterations = Int.MAX_VALUE, initialDelayMillis = 1_200, velocity = 24.dp)
    else Modifier
    Text(title, marquee, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
}

@Composable
internal fun lyricLabel(line: LyricLine, active: Boolean, reading: LyricReading): String {
    val gap = line.gap ?: return line.text
    if (!active) return "♪"
    val seconds by remember(gap, reading) {
        derivedStateOf(structuralEqualityPolicy()) { ((gap.untilMillis - reading.millis.longValue + 999) / 1000).coerceAtLeast(0) }
    }
    return (if (gap.outro) "尾奏" else "下一句") + "  " + duration(seconds.toDouble())
}

internal class LyricReading(position: Long) {
    val millis = mutableLongStateOf(position)
    val active = mutableIntStateOf(-1)
    val outgoing = mutableIntStateOf(-1)
}

@Composable
internal fun rememberLyricReading(
    lines: List<LyricLine>, position: Double, playing: Boolean, offset: Int, remote: LyricClock, sampledAt: Long,
    wordFrames: Boolean, localPosition: (() -> Double)?,
): LyricReading {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val reading = remember(remote, lines, offset) {
        val now = SystemClock.elapsedRealtime()
        val millis = localPosition?.let { (it() * 1000).toLong() } ?: run {
            remote.report((position * 1000).toLong(), now, playing, sampledAt)
            remote.at(now)
        }
        val at = millis - offset
        LyricReading(at).also { it.active.intValue = lines.indexAt(at) }
    }
    val sweepEnds = remember(lines) { lines.map { line -> line.words.maxOfOrNull(LyricWord::sweepEndMillis) ?: -1L } }
    val latestPosition by rememberUpdatedState(position)
    val latestSample by rememberUpdatedState(sampledAt)
    val live by rememberUpdatedState(localPosition)
    val drawWords by rememberUpdatedState(wordFrames)
    LaunchedEffect(reading, playing, offset, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            if (lines.firstOrNull()?.millis?.let { it >= 0 } != true) return@repeatOnLifecycle
            fun sample() {
                val now = SystemClock.elapsedRealtime()
                val local = live
                val millis = if (local != null) (local() * 1000).toLong() else {
                    remote.report((latestPosition * 1000).toLong(), now, playing, latestSample)
                    remote.at(now)
                }
                val at = millis - offset
                val active = lines.indexAt(at)
                val previous = active - 1
                reading.millis.longValue = at
                reading.active.intValue = active
                reading.outgoing.intValue = previous.takeIf { previous >= 0 && at < sweepEnds[previous] } ?: -1
            }
            sample()
            if (!playing) snapshotFlow { latestPosition }.collect { sample() }
            else while (isActive) {
                val at = reading.millis.longValue
                val index = reading.active.intValue
                val nextWord = if (drawWords && index >= 0 && sweepEnds[index] > at)
                    lines[index].words.firstOrNull { it.sweepEndMillis > at } else null
                if (drawWords && (reading.outgoing.intValue >= 0 || nextWord != null && nextWord.millis <= at)) {
                    withFrameNanos { }
                } else {
                    val wake = minOf(at + 220, lines.getOrNull(index + 1)?.millis ?: Long.MAX_VALUE,
                        nextWord?.millis ?: Long.MAX_VALUE)
                    delay((wake - at).coerceAtLeast(1L))
                }
                sample()
            }
        }
    }
    return reading
}

@Composable
private fun LyricStage(
    document: PageData, graph: AppGraph, lines: List<LyricLine>, reading: LyricReading,
    offset: Int, lyricSize: Int, options: () -> Unit, seek: (Double) -> Unit,
) {
    val c = LocalMobileColors.current
    val reduced = LocalReducedMotion.current
    var translate by remember { mutableStateOf(graph.preferences.translate) }
    var roman by remember { mutableStateOf(graph.preferences.lyricRomanization) }
    val hasTranslation = remember(lines) { lines.any { it.translation.isNotBlank() } }
    val hasRomanization = remember(lines) { lines.any { it.romanization.isNotBlank() } }
    val active = reading.active.intValue
    val list = rememberLazyListState()
    val dragging by list.interactionSource.collectIsDraggedAsState()
    var browsing by remember(list) { mutableStateOf(false) }
    val timed = lines.firstOrNull()?.millis?.let { it >= 0 } == true
    LaunchedEffect(dragging) {
        if (dragging) browsing = true
        else if (browsing) {
            delay(2_200)
            snapshotFlow { list.isScrollInProgress }.first { !it }
            browsing = false
        }
    }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().height(40.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(when (val source = document.value.text("source")) {
                "local" -> "本地歌词"
                "qq", "qqmusic" -> "QQ 音乐"
                else -> source.ifBlank { "歌词" }
            }, Modifier.weight(1f), style = MaterialTheme.typography.labelSmall,
                color = c.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            PillAction("译", active = translate && hasTranslation, enabled = hasTranslation) {
                translate = !translate
                graph.preferences.translate = translate
            }
            PillAction("音", active = roman && hasRomanization, enabled = hasRomanization) {
                roman = !roman
                graph.preferences.lyricRomanization = roman
            }
            MobileIcon(Icons.Rounded.TextFields, "歌词设置", soft = true, onClick = options)
        }
        if (lines.isEmpty()) {
            Loading(document)
            if (!document.busy && document.error.isBlank()) Notice("这首歌暂无歌词")
            return@Column
        }
        BoxWithConstraints(Modifier.fillMaxSize()) {
            FollowLyric(list, active, .4f, !dragging && !browsing, reduced, listOf(lyricSize, translate, roman, maxHeight, lines))
            LazyColumn(
                Modifier.fillMaxSize().graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithCache {
                    val mask = Brush.verticalGradient(0f to Color.Transparent, .14f to Color.Black, .84f to Color.Black, 1f to Color.Transparent)
                    onDrawWithContent { drawContent(); drawRect(mask, blendMode = BlendMode.DstIn) }
                },
                state = list,
                contentPadding = PaddingValues(start = 6.dp, end = 6.dp,
                    top = if (timed) maxHeight * .4f else 14.dp, bottom = if (timed) maxHeight * .6f else 14.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                itemsIndexed(lines, key = { i, _ -> i }) { i, line ->
                    val isActive = i == active
                    val sweep = isActive || i == reading.outgoing.intValue
                    val wordTiming = line.words.isNotEmpty() && !reduced
                    val lineAlpha = when {
                        isActive && wordTiming -> LitLyricAlpha
                        isActive || !timed -> 1f
                        i < active -> .56f
                        wordTiming -> UnlitLyricAlpha
                        else -> .46f
                    }
                    val opacity = animateFloatAsState(lineAlpha,
                        tween(if (reduced) 0 else 120), label = "lyric brightness")
                    val emphasis by animateFloatAsState(if (isActive) 1.02f else .96f, tween(if (reduced) 0 else 260, easing = MobileEase), label = "line")
                    Column(Modifier.fillMaxWidth().graphicsLayer {
                        scaleX = emphasis
                        scaleY = emphasis
                        transformOrigin = TransformOrigin(0f, .5f)
                    }.clickable(enabled = line.millis >= 0 && line.gap == null) { seek(((line.millis + offset) / 1000.0).coerceAtLeast(0.0)) }) {
                        if (sweep && wordTiming) {
                            TimedLyricText(line, display(lyricSize, lyricSize + 6), reading.millis, opacity)
                        } else Text(lyricLabel(line, isActive, reading), Modifier.graphicsLayer { alpha = opacity.value }, color = c.text,
                            style = display(lyricSize, lyricSize + 6))
                        if (translate && line.translation.isNotBlank()) Text(line.translation, color = c.secondary,
                            style = MaterialTheme.typography.bodySmall)
                        if (roman && line.romanization.isNotBlank()) Text(line.romanization, color = c.secondary,
                            style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
}

private const val UnlitLyricAlpha = .32f
private const val LitLyricAlpha = .86f

@Composable
private fun TimedLyricText(
    line: LyricLine, style: TextStyle, clock: LongState, opacity: State<Float>,
    modifier: Modifier = Modifier, maxLines: Int = Int.MAX_VALUE,
) {
    val tint = LocalMobileColors.current.text
    var layout by remember(line) { mutableStateOf<TextLayoutResult?>(null) }
    val spans = remember(line) {
        var start = 0
        line.words.map { word ->
            val range = start until start + word.text.length
            start += word.text.length
            word to range
        }
    }
    Text(
        line.text,
        modifier.drawWithCache {
            val result = layout
            val visibleEnd = result?.getLineEnd(result.lineCount - 1, visibleEnd = true) ?: 0
            val glyphs = if (result == null) emptyList() else spans.map { (_, range) ->
                buildList {
                    var start = range.first
                    while (start <= range.last && start < visibleEnd) {
                        val last = minOf(range.last + 1, visibleEnd, result.getLineEnd(result.getLineForOffset(start)))
                        if (last <= start) break
                        val path = result.getPathForRange(start, last)
                        add(path to path.getBounds())
                        start = last
                    }
                }
            }
            val widths = glyphs.map { fragments -> fragments.sumOf { (_, bounds) -> bounds.width.toDouble() }.toFloat() }
            var prefixEnd = 0
            var prefix = androidx.compose.ui.graphics.Path()
            onDrawWithContent {
                if (result == null) return@onDrawWithContent
                val baseAlpha = minOf(UnlitLyricAlpha, opacity.value)
                // The sweep is composited over the dim text. Its opaque end must match the faded line.
                val color = tint.copy(alpha = (opacity.value - baseAlpha) / (1f - baseAlpha))
                drawText(result, color = tint.copy(alpha = baseAlpha))
                val now = clock.longValue
                val firstUnfinished = spans.indexOfFirst { (word, _) -> now < word.sweepEndMillis }
                    .let { if (it < 0) spans.size else it }
                val complete = minOf(visibleEnd, spans.getOrNull(firstUnfinished - 1)?.second?.last?.plus(1) ?: 0)
                val solid = SolidColor(color)
                if (complete > 0) {
                    if (complete != prefixEnd) {
                        prefix = result.getPathForRange(0, complete)
                        prefixEnd = complete
                    }
                    clipPath(prefix) { drawText(result, solid, alpha = 1f) }
                }
                for (index in firstUnfinished until spans.size) {
                    val word = spans[index].first
                    if (now <= word.millis) break
                    val width = widths[index]
                    val feather = (width * .24f).coerceIn(3.dp.toPx(), 10.dp.toPx())
                    var edge = (width + feather) * word.sweepProgress(now)
                    for ((path, bounds) in glyphs[index]) {
                        if (edge <= 0f) break
                        if (edge >= bounds.width + feather) clipPath(path) { drawText(result, solid, alpha = 1f) }
                        else {
                            val x = bounds.left + edge
                            val brush = Brush.horizontalGradient(listOf(color, color.copy(alpha = 0f)), x - feather, x)
                            clipPath(path) { drawText(result, brush, alpha = 1f) }
                        }
                        edge -= bounds.width
                    }
                }
            }
        },
        style = style,
        maxLines = maxLines,
        overflow = TextOverflow.Ellipsis,
        color = tint,
        onTextLayout = { layout = it },
    )
}

@Composable
internal fun PlaybackSheet(
    kind: String, graph: AppGraph, a: Actions, onNavigate: () -> Unit = {},
    artworkMode: Boolean = false, onArtworkMode: (Boolean) -> Unit = {},
    onLyricsChanged: (Int, Int) -> Unit = { _, _ -> }, lyricDocument: JSONObject? = null,
    savingLyric: Boolean = false, onSelectLyric: (String?, String?) -> Unit = { _, _ -> }, close: () -> Unit,
) {
    val zone = selectedPlaybackZone(graph)
    val state by graph.runtime.state.collectAsStateWithLifecycle()
    val zones by graph.runtime.zones.collectAsStateWithLifecycle()
    val endpoints by graph.runtime.outputEndpoints.collectAsStateWithLifecycle()
    val song = zone.track(graph, state)
    val id = zone.text("id")
    val titles = mapOf("queue" to "播放队列", "signal" to "完整信号路径", "outputs" to "选择播放设备",
        "transfer" to "无缝流转", "sleep" to "睡眠定时", "lyrics" to "歌词设置",
        "sound" to "音量与声音设置", "menu" to "歌曲操作")
    fun navigate(page: Page) { a.nav.open(page); close(); onNavigate() }
    MobileSheet(titles[kind].orEmpty(), close) {
        when (kind) {
            "queue" -> {
                val inline = zone.rows("queue")
                val count = zone.queueCount()
                val revision = zone.optLong("queue_revision", -1)
                var loaded by remember(id, revision) { mutableStateOf(emptyList<JSONObject>()) }
                var error by remember(id, revision) { mutableStateOf("") }
                var retry by remember(id, revision) { mutableIntStateOf(0) }
                val core = graph.api.value
                val needsQueue = inline.size < count && loaded.size < count
                LaunchedEffect(core, id, revision, needsQueue, retry) {
                    if (core == null || !needsQueue) return@LaunchedEffect
                    error = ""
                    try {
                        loaded = buildList {
                            val path = "zones/${pathId(id)}/queue?limit=500&revision=$revision"
                            while (size < count) {
                                val page = core.request("$path&offset=$size").rows()
                                check(page.isNotEmpty()) { "播放队列已变化，请重试" }
                                addAll(page)
                            }
                        }
                    } catch (failure: CancellationException) {
                        throw failure
                    } catch (failure: Exception) {
                        error = failure.message ?: "播放队列暂时无法读取"
                    }
                }
                val rows = inline.ifEmpty { loaded }
                if (count == 0) Notice("播放队列为空")
                if (needsQueue && error.isBlank()) LinearProgressIndicator(Modifier.fillMaxWidth())
                if (needsQueue && error.isNotBlank()) {
                    Notice(error)
                    TextButton({ retry++ }) { Text("重试") }
                }
                if (rows.isNotEmpty()) {
                    var save by remember { mutableStateOf(false) }
                    var clear by remember { mutableStateOf(false) }
                    var name by rememberSaveable { mutableStateOf("") }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton({ save = !save }) { Text("存为歌单") }
                        OutlinedButton({ clear = true }) { Text("清空") }
                    }
                    if (save) {
                        StudioField(name, { name = it }, "歌单名称")
                        Button({ a.run {
                            requireNotNull(graph.api.value).request("playlists", "POST",
                                json("name" to name.trim(), "track_ids" to JSONArray(rows.map { it.text("id") })))
                            a.message = "已保存为歌单"; close()
                        } }, enabled = name.isNotBlank()) { Text("保存") }
                    }
                    if (clear) AlertDialog(onDismissRequest = { clear = false }, title = { Text("清空播放队列？") },
                        confirmButton = { TextButton({ a.run {
                            requireNotNull(graph.api.value).request("zones/${pathId(id)}/queue", "DELETE"); close()
                        } }) { Text("清空") } },
                        dismissButton = { TextButton({ clear = false }) { Text("取消") } })
                    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 410.dp)) {
                        itemsIndexed(rows, key = { i, row -> "${row.text("id")}:$i" }) { index, row ->
                            TrackRow(graph, Track(row), a, { a.run { graph.runtime.control("play", json("queue_index" to index)); close() } })
                        }
                    }
                }
            }
            "signal" -> SignalPathCard(graph, song, zone, zones, endpoints, zone.local(graph), state)
            "outputs", "transfer" -> {
                val transferring = kind == "transfer"
                LaunchedEffect(graph) { graph.runtime.refreshOutputEndpoints() }
                val available = zones.filter { row -> endpoints[row.text("endpoint_id")]?.optBoolean("online") == true &&
                    row.text("id") != "offline" && (!transferring || row.text("id") != id) }
                if (available.isEmpty()) Notice("暂时没有可用的播放设备")
                available.forEach { row ->
                    MobileRow(row.playbackName(graph), if (row.text("id") == id) "当前输出" else "", MobileIcons.Speaker) {
                        a.run {
                            if (transferring) {
                                requireNotNull(graph.api.value).request("zones/${pathId(id)}/transfer", "POST",
                                    json("target_zone_id" to row.text("id"), "expected_playback_id" to zone.opt("playback_id")))
                            }
                            graph.runtime.selectZone(row.text("id"))
                            close()
                        }
                    }
                }
                MobileRow("管理设备与同步组") { navigate(Page("devices")) }
            }
            "sleep" -> {
                val active by graph.runtime.sleepUntil.collectAsStateWithLifecycle()
                if (active > 0) Text("已设定睡眠定时")
                for (minutes in listOf(15, 30, 45, 60)) MobileRow("$minutes 分钟后暂停") {
                    graph.runtime.sleepAfter(minutes); close()
                }
                if (active > 0) TextButton({ graph.runtime.sleepAfter(0); close() }) { Text("关闭定时") }
            }
            "lyrics" -> {
                val source = lyricDocument?.text("preferred_source").orEmpty()
                if (lyricDocument != null) {
                    val plugins = rememberPage(graph, "plugins")
                    val providers = plugins.value.rows().filter { plugin ->
                        val capabilities = plugin.optJSONArray("capabilities") ?: return@filter false
                        (0 until capabilities.length()).any { capabilities.optString(it) == "lyric_lookup_v1" }
                    }
                    val selected = lyricDocument.child("selection").text("source")
                    val options = listOf(null to "使用 Core 默认歌词来源", "@original" to "跟随歌曲音源") +
                        providers.map { it.text("id") to it.text("name") }
                    var choosing by remember { mutableStateOf(false) }
                    Box {
                        val label = options.firstOrNull { it.first.orEmpty() == selected }?.second ?: selected
                        TextButton(onClick = { choosing = true }, enabled = !savingLyric) { Text("歌词来源 · $label") }
                        DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                            for ((id, name) in options) DropdownMenuItem(text = { Text(name) }, onClick = {
                                choosing = false
                                onSelectLyric(id, null)
                            })
                        }
                    }
                }
                val choices = lyricDocument?.child("match")?.rows("candidates").orEmpty()
                if (choices.isNotEmpty() && source.isNotBlank()) {
                    Text("选择歌词录音", style = MaterialTheme.typography.titleSmall)
                    for (candidate in choices) {
                        val parts = listOf(candidate.text("artist"), candidate.text("album"),
                            candidate.optInt("disc_number").takeIf { it > 0 }?.let { "碟 $it" }.orEmpty(),
                            candidate.optInt("track_number").takeIf { it > 0 }?.let { "第 $it 轨" }.orEmpty(),
                            duration(candidate.optDouble("duration", 0.0)))
                        TextButton(onClick = { onSelectLyric(source, candidate.text("id")) }, enabled = !savingLyric) {
                            Column(Modifier.fillMaxWidth()) {
                                Text(candidate.text("title"))
                                Text(parts.filter(String::isNotBlank).joinToString(" · "), style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
                var offset by remember { mutableIntStateOf(graph.preferences.lyricOffset) }
                var size by remember { mutableIntStateOf(graph.preferences.lyricSize) }
                Text("歌词偏移 · $offset ms", style = Tabular)
                Slider(offset.toFloat(), { offset = it.toInt() / 50 * 50 }, valueRange = -5000f..5000f,
                    onValueChangeFinished = { graph.preferences.lyricOffset = offset; onLyricsChanged(offset, size) })
                Text("字号 · $size")
                Slider(size.toFloat(), { size = it.toInt() }, valueRange = 16f..30f,
                    onValueChangeFinished = { graph.preferences.lyricSize = size; onLyricsChanged(offset, size) })
                TextButton({ offset = 0; size = 21; graph.preferences.lyricOffset = offset; graph.preferences.lyricSize = size; onLyricsChanged(offset, size) }) { Text("恢复默认") }
            }
            "sound" -> {
                val available = zones.filter { row -> row.text("id") == "offline" ||
                    endpoints[row.text("endpoint_id")]?.optBoolean("online") == true }
                var target by remember(id) { mutableStateOf(id) }
                var choosing by remember { mutableStateOf(false) }
                val output = available.firstOrNull { it.text("id") == target } ?: available.firstOrNull()
                if (output == null) Text("暂无在线的播放设备") else {
                    Box {
                        TextButton(onClick = { choosing = true }) { Text("调节设备 · ${output.playbackName(graph)}") }
                        DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                            for (option in available) DropdownMenuItem(text = { Text(option.playbackName(graph)) }, onClick = {
                                target = option.text("id")
                                choosing = false
                            })
                        }
                    }
                    OutputVolumeSlider(graph, a, output, endpoints[output.text("endpoint_id")])
                }
                MobileRow("本机输出与 USB DAC") { navigate(Page("output")) }
                MobileRow("DSP 声学处理") { navigate(Page("dsp")) }
            }
            "menu" -> {
                MobileRow(if (artworkMode) "切换为封面样式" else "切换为唱片样式", icon = MobileIcons.Playlists) {
                    onArtworkMode(!artworkMode)
                    close()
                }
                if (song != null) TrackActions(graph, song, a, close, onNavigate = onNavigate)
            }
        }
    }
}
