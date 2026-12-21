@file:OptIn(
    androidx.media3.common.util.UnstableApi::class,
    androidx.compose.material3.ExperimentalMaterial3Api::class,
    androidx.compose.foundation.layout.ExperimentalLayoutApi::class,
)

package com.rmusic.nativeapp.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.*
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.updateTransition
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.*
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.*
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.animation.core.Animatable
import coil3.BitmapImage
import coil3.compose.AsyncImage
import coil3.decode.DataSource
import coil3.memory.MemoryCache
import coil3.request.SuccessResult
import coil3.request.ImageRequest
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.animateFloatAsState
import com.rmusic.core.*
import com.rmusic.nativeapp.*
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject

// Route identity includes Core's immutable entity IDs, never an artist/album name match.
data class Page(
    val kind: String = "home",
    val id: String = "",
    val name: String = "",
    val path: String = "",
)

class Navigation {
    var pages by mutableStateOf(listOf(Page()))
    var forward = true
        private set
    val current
        get() = pages.last()

    fun open(page: Page) {
        forward = true
        if (current != page) pages = (pages + page).takeLast(32)
    }

    companion object {
        val saver =
            androidx.compose.runtime.saveable.Saver<Navigation, String>(
                save = {
                    org.json
                        .JSONArray(
                            it.pages.map { p ->
                                json(
                                    "kind" to p.kind,
                                    "id" to p.id,
                                    "name" to p.name,
                                    "path" to p.path,
                                )
                            }
                        )
                        .toString()
                },
                restore = { v ->
                    Navigation().apply {
                        pages =
                            runCatching {
                                    org.json.JSONArray(v).objects().map {
                                        Page(
                                            it.text("kind"),
                                            it.text("id"),
                                            it.text("name"),
                                            it.text("path"),
                                        )
                                    }
                                }
                                .getOrDefault(listOf(Page())).ifEmpty { listOf(Page()) }
                    }
                },
            )
    }

    fun back() {
        forward = false
        if (pages.size > 1) pages = pages.dropLast(1)
    }

    fun root(kind: String) {
        pages = listOf(Page(kind))
    }
}

class Actions(val graph: AppGraph, val nav: Navigation) {
    var message by mutableStateOf("")
    var importFile by mutableStateOf<Pair<String, String>?>(null)
    var selectedTrack by mutableStateOf<Track?>(null)

    fun details(track: Track) {
        selectedTrack = track
        nav.open(Page("track-detail", track.id, "歌曲资料"))
    }
    var favorites by mutableStateOf<Set<String>>(emptySet())
    private val favoriteRequests = Mutex()
    var selecting by mutableStateOf(false)
    var selection by mutableStateOf<Map<String, Track>>(emptyMap())

    var selectionOrder by mutableStateOf<List<String>>(emptyList())

    fun finishSelection() {
        selecting = false
        selection = emptyMap()
        selectionOrder = emptyList()
    }

    fun toggle(t: Track) {
        selection = if (t.id in selection) selection - t.id else selection + (t.id to t)
    }

    fun run(block: suspend () -> Unit) {
        graph.scope.launch {
            try {
                block()
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                message = e.message ?: "操作失败"
            }
        }
    }

    fun play(rows: List<JSONObject>, index: Int = 0, continuation: JSONObject? = null) = run {
        graph.runtime.play(rows.map(::Track), index, continuation)
    }

    fun entity(t: Track, kind: String, name: String = "") = run {
        val links =
            graph.api.value!!.request(
                "library/links",
                "POST",
                json(
                    "track_id" to t.id,
                    "resolve_credits" to true,
                    "artist" to t.artist,
                    "album" to t.album,
                    "source" to t.raw.text("source"),
                    "provider_data" to t.data,
                ),
            )
        val id =
            if (kind == "album") links.child("album").text("id")
            else links.rows("artists").firstOrNull { it.text("name") == name }?.text("id").orEmpty()
        require(id.isNotEmpty()) { "尚无明确的${kind}身份资料" }
        nav.open(Page(kind, id, if (kind == "album") t.album else name))
    }

    fun albumArtist(album: JSONObject, track: Track? = null, albumTracks: List<JSONObject> = emptyList()) = run {
        val core = requireNotNull(graph.api.value) { "请先连接 Core" }
        val detail = if (track == null) core.request("library/catalog/album/${pathId(album.text("id"))}?remote=false") else null
        val anchor = track ?: Track(requireNotNull(detail).child("anchor"))
        val name = anchor.raw.text("album_artist").ifBlank { album.text("artist").ifBlank { anchor.artist } }
        val tracks = detail?.child("local")?.rows() ?: albumTracks
        val representative = tracks.firstOrNull {
            it.text("artist").equals(name, ignoreCase = true) ||
                Track(it).credits.any { credit -> credit.text("name").equals(name, ignoreCase = true) }
        }?.let(::Track) ?: anchor
        val links = core.request("library/links", "POST", json(
            "track_id" to representative.id, "resolve_credits" to true, "artist" to representative.artist,
            "album" to representative.album, "album_artist" to name, "source" to representative.raw.text("source"),
            "provider_data" to representative.data,
        ))
        val credit = links.rows("artists").singleOrNull { it.text("name").equals(name, ignoreCase = true) }
        if (credit == null) {
            val matches = core.request("library/artists?q=${pathId(name)}").rows()
                .filter { it.text("name").equals(name, ignoreCase = true) }
            val match = matches.singleOrNull()
            if (match != null) nav.open(Page("artist", match.text("id"), match.text("name")))
            else nav.open(Page("search", id = name))
        } else nav.open(Page("artist", credit.text("id"), credit.text("name")))
    }

    suspend fun loadFavorites() = favoriteRequests.withLock {
        graph.api.value?.request("favorites")?.let { favorites = it.favoriteIds() }
    }

    fun favorite(t: Track, liked: Boolean = t.id !in favorites) = run {
        favoriteRequests.withLock {
            val core = requireNotNull(graph.api.value) { "请连接 Core 后再修改我喜欢" }
            favorites = core.request("favorites/${pathId(t.id)}", "PUT", json("liked" to liked)).favoriteIds()
            message = if (liked) "已加入我喜欢" else "已取消喜欢"
        }
    }
}

private fun JSONObject.favoriteIds(): Set<String> =
    (optJSONArray("alias_track_ids") ?: optJSONArray("track_ids"))
        ?.let { (0 until it.length()).map(it::optString).toSet() }.orEmpty()

private val tabs = listOf(
    Triple("home", "首页", MobileIcons.Home),
    Triple("discover", "发现", MobileIcons.Compass),
    Triple("library", "曲库", MobileIcons.Library),
    Triple("playlists", "歌单", MobileIcons.Playlists),
    Triple("profile", "我的", MobileIcons.User),
)

@Composable
fun RMusicRoot(graph: AppGraph) {
    val api by graph.api.collectAsStateWithLifecycle()
    val restoring by graph.restoring.collectAsStateWithLifecycle()
    val coreEntry by graph.coreEntry.collectAsStateWithLifecycle()
    val connectionError by graph.connectionError.collectAsStateWithLifecycle()
    var theme by remember { mutableStateOf(graph.preferences.theme) }
    var reduced by remember { mutableStateOf(graph.preferences.reducedMotion) }
    MobileTheme(theme, reduced) {
        val dark = LocalMobileColors.current.dark
        val activity = androidx.compose.ui.platform.LocalContext.current as? android.app.Activity
        SideEffect {
            activity?.window?.let { window ->
                androidx.core.view.WindowCompat.getInsetsController(window, window.decorView).apply {
                    isAppearanceLightStatusBars = !dark
                    isAppearanceLightNavigationBars = !dark
                }
            }
        }
        Surface(Modifier.fillMaxSize(), color = LocalMobileColors.current.background) {
            val current = api
            when {
                restoring && current == null -> LaunchScreen()
                current == null -> CoreOnboarding(graph)
                else -> key(current.session.cacheNamespace) {
                    var switching by rememberSaveable { mutableStateOf(false) }
                    var browsingOffline by rememberSaveable { mutableStateOf(false) }
                    val waiting = coreEntry
                    when {
                        switching -> CoreOnboarding(graph, current.session.address,
                            onExit = { switching = false },
                            onConnected = { switching = false; browsingOffline = false })
                        waiting != null && !browsingOffline -> CoreReconnectScreen(current.session.address,
                            waiting == AppGraph.CoreEntry.Reconnecting, connectionError,
                            graph::retryConnection, { switching = true }, { browsingOffline = true })
                        else -> {
                            val lifecycle = LocalLifecycleOwner.current.lifecycle
                            LaunchedEffect(current, lifecycle, waiting) {
                                if (waiting == null) lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                                    graph.runtime.followRemotePlayback(current)
                                }
                            }
                            AppShell(graph, theme, reduced,
                                startOffline = browsingOffline,
                                onTheme = { graph.preferences.theme = it; theme = it },
                                onMotion = { graph.preferences.reducedMotion = it; reduced = it },
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun AppShell(
    graph: AppGraph, theme: String, reduced: Boolean, startOffline: Boolean,
    onTheme: (String) -> Unit, onMotion: (Boolean) -> Unit,
) {
    val nav = rememberSaveable(saver = Navigation.saver) {
        Navigation().apply { if (startOffline) open(Page("downloads", "offline")) }
    }
    val actions = remember { Actions(graph, nav) }
    val pageState = rememberSaveableStateHolder()
    val keptPages = remember { mutableSetOf<String>() }
    val activePages = nav.pages.map(Page::stateKey).toSet()
    LaunchedEffect(activePages) {
        (keptPages - activePages).forEach(pageState::removeState)
        keptPages.retainAll(activePages)
        keptPages.addAll(activePages)
    }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(actions, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            graph.runtime.collectionRevision.collectLatest {
                delay(120)
                try { actions.loadFavorites() }
                catch (e: CancellationException) { throw e }
                catch (_: Exception) { /* Keep the last known favorites while reconnecting. */ }
            }
        }
    }
    var full by rememberSaveable { mutableStateOf(false) }
    var queue by remember { mutableStateOf(false) }
    var chooseOutput by remember { mutableStateOf(false) }
    val error by graph.connectionError.collectAsStateWithLifecycle()
    val notice by graph.notice.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(actions.message) {
        if (actions.message.isNotBlank()) {
            snackbar.showSnackbar(actions.message, duration = SnackbarDuration.Short)
            actions.message = ""
        }
    }
    LaunchedEffect(notice) {
        if (notice.isNotBlank()) {
            snackbar.showSnackbar(notice, duration = SnackbarDuration.Short)
            graph.report("")
        }
    }
    BackHandler(nav.pages.size > 1 && !full && !queue) { nav.back() }
    BackHandler(actions.selecting && !full && !queue) { actions.finishSelection() }
    LaunchedEffect(nav.current) { actions.finishSelection() }
    val colors = LocalMobileColors.current
    val dockVisible = !WindowInsets.isImeVisible && nav.current.kind != "search"
    val scrollBehindDock = dockVisible
    val transition = updateTransition(nav.current, label = "page")
    val playerTransition = updateTransition(full, label = "player expansion")
        Box(Modifier.fillMaxSize().background(colors.background)) {
        // Keep scroll and navigation state but suspend invisible screen collectors and marquees.
        val libraryOwner = androidx.lifecycle.compose.rememberLifecycleOwner(
            if (full && playerTransition.currentState) Lifecycle.State.CREATED else Lifecycle.State.RESUMED
        )
        CompositionLocalProvider(LocalLifecycleOwner provides libraryOwner) {
        Scaffold(
            modifier = Modifier.fillMaxSize().systemBarsPadding().imePadding(),
            containerColor = Color.Transparent,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            snackbarHost = { SnackbarHost(snackbar, Modifier.padding(bottom = if (actions.selecting) 64.dp else 0.dp)) },
            topBar = {
                if (error.isNotBlank()) ConnectionBanner(error, { graph.retryConnection() }) {
                    nav.open(Page("downloads", "offline"))
                }
            },
            bottomBar = {
                if (dockVisible) {
                    Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        MiniPlayer(graph, actions, { full = true }, { queue = true }, { chooseOutput = true })
                        Row(
                            Modifier.fillMaxWidth().height(58.dp).shadow(7.dp, GlassShape).clip(GlassShape)
                                .background(colors.glass.copy(alpha = 1f)).border(1.dp, colors.line, GlassShape).padding(4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            tabs.forEach { (kind, title, icon) ->
                                val picked = nav.pages.first().kind == kind
                                Column(
                                    Modifier.weight(1f).fillMaxHeight().clip(RoundedCornerShape(16.dp))
                                        .clickable(role = androidx.compose.ui.semantics.Role.Tab) {
                                            actions.selecting = false
                                            actions.selection = emptyMap()
                                            nav.root(kind)
                                        },
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterVertically),
                                ) {
                                    val tint by animateColorAsState(if (picked) colors.accent else colors.muted,
                                        tween(if(reduced) 0 else 180), label="tab tint")
                                    val lift = animateFloatAsState(if (picked) 1f else 0f,
                                        tween(if (reduced) 0 else 240, easing=MobileEase), label="tab lift")
                                    Icon(icon, null, Modifier.size(21.dp).graphicsLayer {
                                        translationY = -lift.value * 1.dp.toPx()
                                        scaleX = 1f + .07f * lift.value
                                        scaleY = scaleX
                                    }, tint)
                                    Text(title, color = tint, fontSize = 10.sp, fontWeight = FontWeight.Medium)
                                }
                            }
                        }
                    }
                }
            },
        ) { padding ->
            val dockHeight = padding.calculateBottomPadding()
            Box(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding())) {
                transition.AnimatedContent(
                    transitionSpec = {
                        val isTab = tabs.any { it.first == initialState.kind } && tabs.any { it.first == targetState.kind }
                        val motion = when {
                            reduced -> EnterTransition.None togetherWith ExitTransition.None
                            isTab -> fadeIn(tween(215, easing = MobileEase)) togetherWith fadeOut(tween(180, easing = MobileEase))
                            nav.forward -> {
                                val timing = tween<androidx.compose.ui.unit.IntOffset>(330, easing = MobileEase)
                                (slideInHorizontally(timing) { it / 3 } + fadeIn(tween(210, easing = MobileEase))) togetherWith
                                    slideOutHorizontally(timing) { -it / 11 }
                            }
                            else -> {
                                val timing = tween<androidx.compose.ui.unit.IntOffset>(290, easing = MobileEase)
                                (slideInHorizontally(timing) { -it / 11 } togetherWith
                                    (slideOutHorizontally(timing) { it / 3 } + fadeOut(tween(250))))
                                    .apply { targetContentZIndex = -1f }
                            }
                        }
                        motion using null
                    },
                ) { page ->
                    val underlap = scrollBehindDock && tabs.any { it.first == page.kind }
                    Column(Modifier.fillMaxSize().background(colors.background).padding(bottom = if (underlap) 0.dp else dockHeight)) {
                        if (page.kind != "home") {
                            val root = tabs.any { it.first == page.kind } && page.path.isBlank()
                            MobileAppBar(
                                if (page.kind in setOf("album", "artist", "tracks", "track-detail", "folder"))
                                    page.name.ifBlank { routeTitle(page.kind) } else routeTitle(page.kind),
                                onBack = if (!root) ({ nav.back() }) else null,
                            ) {
                                if (root) MobileIcon(MobileIcons.Search, "搜索", soft = true) {
                                    nav.open(Page("search"))
                                }
                            }
                        }
                        CompositionLocalProvider(LocalDockInset provides if (underlap) dockHeight else 0.dp) {
                            pageState.SaveableStateProvider(page.stateKey()) {
                                when (page.kind) {
                                    "home" -> HomePage(graph, actions) { full = true }
                                    "recent" -> RecentPage(graph, actions)
                                    "discover" -> DiscoveryPage(graph, actions)
                                    "recommendations" -> OnlineMediaPage(graph, actions)
                                    "providers" -> ProviderSettingsPage(graph, actions)
                                    "credits", "works" -> CreditsWorksPage(graph, actions, page)
                                    "merge-suggestions" -> MergeSuggestionsPage(graph, actions)
                                    "dsp" -> SharedDspPage(graph, actions)
                                    "library", "favorites" -> LibraryPage(graph, actions, page)
                                    "playlists" -> PlaylistsPage(graph, actions)
                                    "import" -> PlaylistImportPage(graph, actions)
                                    "search" -> SearchPage(graph, actions, page.id, page.path)
                                    "artist", "album" -> EntityPage(graph, actions, page)
                                    "tracks" -> TracksPage(graph, actions, page)
                                    "folder" -> Column(Modifier.padding(horizontal = 20.dp)) { LibraryFolders(graph, actions, page.id, page.path) }
                                    "track-detail" -> TrackDetails(graph, page, actions)
                                    "daily" -> DailyPage(graph, actions)
                                    "explore" -> DailyPage(graph, actions, page.id.toIntOrNull() ?: 40)
                                    "devices" -> DevicesPage(graph, actions)
                                    "profile" -> ProfilePage(graph, actions)
                                    "appearance" -> AppearancePage(theme, reduced, onTheme, onMotion)
                                    "settings", "quality" -> SettingsPage(graph, actions, page.kind)
                                    "output" -> DevicesPage(graph, actions, localOnly = true)
                                    "groups" -> DeviceGroupsPage(graph, actions)
                                    "downloads" -> DownloadsPage(graph, actions, offlineOnly = page.id == "offline")
                                    "stats" -> StatsPage(graph, actions)
                                    "core" -> CorePage(graph, actions)
                                    "core-storage" -> CoreStoragePage(graph, actions)
                                    "metadata-review" -> LibraryCuratePage(graph, actions)
                                    "account", "jobs", "maintenance", "guests", "core-library" -> CoreToolsPage(graph, actions, page.kind)
                                }
                            }
                        }
                    }
                }
                if (actions.selecting) {
                    Row(Modifier.align(Alignment.BottomCenter).padding(bottom = dockHeight).padding(horizontal = 20.dp, vertical = 6.dp)
                        .fillMaxWidth().clip(PillShape).background(colors.raised).border(1.dp, colors.line, PillShape)
                        .padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("已选 ${actions.selection.size}", Modifier.weight(1f))
                        SelectionActions(graph, actions)
                        MobileIcon(Icons.Rounded.Close, "结束多选") { actions.finishSelection() }
                    }
                }
            }
        }
        }
        playerTransition.AnimatedVisibility(
            visible = { it },
            enter = if (reduced) EnterTransition.None else slideInVertically(spring(dampingRatio = 1f, stiffness = 400f)) { it },
            exit = if (reduced) ExitTransition.None else slideOutVertically(spring(dampingRatio = 1f, stiffness = 520f)) { it },
        ) {
            PlayerScreen(graph, actions, { full = false }) { full = false }
        }
    }
    if (queue) PlaybackSheet("queue", graph, actions) { queue = false }
    if (chooseOutput) PlaybackSheet("outputs", graph, actions) { chooseOutput = false }
}

private fun Page.stateKey(): String = org.json.JSONArray(listOf(kind, id, name, path)).toString()

private fun routeTitle(kind: String) = when (kind) {
    "discover" -> "发现"
    "recommendations" -> "在线媒体"
    "recent" -> "最近播放"
    "library" -> "曲库"
    "playlists" -> "歌单"
    "profile" -> "我的音乐"
    "providers" -> "插件与平台音源"
    "credits" -> "演职员"
    "works" -> "作品"
    "merge-suggestions" -> "整理曲库"
    "dsp" -> "DSP 声学处理"
    "favorites" -> "我喜欢"
    "import" -> "歌单导入导出"
    "search" -> "搜索"
    "album" -> "专辑"
    "artist" -> "艺人"
    "track-detail" -> "歌曲资料"
    "daily" -> "今日私享歌单"
    "explore" -> "歌曲探索"
    "devices" -> "播放设备与同步组"
    "groups" -> "设备组合"
    "appearance" -> "外观"
    "quality" -> "音质与音频缓存"
    "output" -> "本机输出与 USB DAC"
    "settings" -> "全部设置"
    "downloads" -> "本机离线音乐"
    "stats" -> "聆听统计与历史"
    "core" -> "Core 连接"
    "account" -> "账号与安全"
    "jobs" -> "后台任务"
    "maintenance" -> "系统与恢复"
    "core-library" -> "曲库与资料"
    "metadata-review" -> "曲目资料校对"
    "core-storage" -> "音频存储"
    "guests" -> "外部访客"
    else -> "曲库"
}

private const val CoverFadeMillis = 640
private val CoverEase = CubicBezierEasing(.32f, .04f, .24f, 1f)

@Composable
fun Artwork(
    graph: AppGraph, path: String, modifier: Modifier = Modifier,
    round: Boolean = false, radius: Int = 12, identity: String = path, retainWhileLoading: Boolean = false,
) {
    val api by graph.api.collectAsStateWithLifecycle()
    val session = api?.session?.cacheNamespace
    val url = api?.image(path)
    val reduced = LocalReducedMotion.current
    val colors = LocalMobileColors.current
    val tones = remember(identity, colors.dark) { placeholderTones(identity, colors.dark) }
    val shape = if (round) CircleShape else RoundedCornerShape(radius.dp)
    val offline = graph.runtime.selectedZone.value == "offline"
    var renderedSize by remember { mutableStateOf(IntSize.Zero) }
    val request = remember(url, session, offline, renderedSize, retainWhileLoading) {
        if (url == null || session == null) null else ImageRequest.Builder(graph.application)
            .data(url).networkCachePolicy(if (offline) coil3.request.CachePolicy.DISABLED else coil3.request.CachePolicy.ENABLED)
            .memoryCacheKey(artworkMemoryKey(session, url)).diskCacheKey(artworkCacheKey(session, url))
            .apply { if (retainWhileLoading && renderedSize.width > 0 && renderedSize.height > 0)
                size(renderedSize.width, renderedSize.height) }
            .build()
    }
    val measure = if (retainWhileLoading) Modifier.onSizeChanged { renderedSize = it } else Modifier
    Box(modifier.then(measure).clip(shape).background(Brush.linearGradient(tones)), contentAlignment = Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val r = size.minDimension * .32f
            drawCircle(Color.White.copy(alpha = .18f), r, center.copy(x = size.width * .69f, y = size.height * .35f))
            drawCircle(Color.White.copy(alpha = .28f), r * .64f, center,
                style = androidx.compose.ui.graphics.drawscope.Stroke(width = size.minDimension * .019f))
            drawCircle(Color.White.copy(alpha = .27f), r * .24f, center)
        }
        if (retainWhileLoading) {
            RetainedCover(request, graph, session, reduced, renderedSize.width > 0 && renderedSize.height > 0)
        } else if (request != null) key(session, url) {
            ArtworkThumbnail(request, graph.images, reduced)
        }
    }
}

@Composable
internal fun ArtworkThumbnail(request: ImageRequest, loader: coil3.ImageLoader, reduced: Boolean) {
    var source by remember { mutableStateOf<DataSource?>(null) }
    val immediate = reduced || source.isCachedCover()
    val opacity = animateFloatAsState(
        if (source != null) 1f else 0f,
        if (immediate) androidx.compose.animation.core.snap() else tween(CoverFadeMillis, easing = CoverEase),
        label = "cover reveal",
    )
    AsyncImage(request, null, loader, Modifier.fillMaxSize().graphicsLayer {
        alpha = if (immediate) 1f else opacity.value
    }, onSuccess = { source = it.result.dataSource }, contentScale = androidx.compose.ui.layout.ContentScale.Crop)
}

private fun DataSource?.isCachedCover() = this == DataSource.MEMORY_CACHE || this == DataSource.DISK

@Composable
private fun RetainedCover(request: ImageRequest?, graph: AppGraph, session: String?, reduced: Boolean, measured: Boolean) {
    // Reuse the decoded thumbnail while the full-size cover loads.
    var shown by remember(session) {
        val key = request?.memoryCacheKey
        val thumbnail = key?.let { graph.images.memoryCache?.get(MemoryCache.Key(it))?.image }
        mutableStateOf<Painter?>((thumbnail as? BitmapImage)?.bitmap?.asImageBitmap()?.let(::BitmapPainter))
    }
    var outgoing by remember(session) { mutableStateOf<Painter?>(null) }
    var shownKey by remember(session) { mutableStateOf(request?.diskCacheKey) }
    val fade = remember(session) { Animatable(1f) }
    LaunchedEffect(request, reduced, measured) {
        if (!measured) return@LaunchedEffect
        val result = if (request == null) {
            // A track change can publish its artwork URI just after the new track.
            if (shown != null) delay(250)
            null
        } else {
            graph.images.execute(request) as? SuccessResult
        }
        val incoming = (result?.image as? BitmapImage)?.bitmap?.asImageBitmap()?.let(::BitmapPainter)
        val sameCover = shown != null && shownKey == request?.diskCacheKey
        val cachedOnMount = shown == null && result?.dataSource.isCachedCover()
        shownKey = request?.diskCacheKey
        if (shown == incoming || reduced || cachedOnMount || (sameCover && incoming != null)) {
            outgoing = null
            shown = incoming
            fade.snapTo(1f)
            return@LaunchedEffect
        }
        outgoing = shown
        fade.snapTo(0f)
        shown = incoming
        fade.animateTo(1f, tween(CoverFadeMillis, easing = CoverEase))
        outgoing = null
    }
    val crop = androidx.compose.ui.layout.ContentScale.Crop
    outgoing?.let { image ->
        Image(image, null, Modifier.fillMaxSize().graphicsLayer {
            alpha = if (shown == null) 1f - fade.value else 1f
        }, contentScale = crop)
    }
    shown?.let { image ->
        Image(image, null, Modifier.fillMaxSize().graphicsLayer { alpha = fade.value }, contentScale = crop)
    }
}

private fun placeholderTones(key: String, dark: Boolean): List<Color> {
    val tones = listOf(0xffb78778L to 0xffe4c4a6L, 0xff687e91L to 0xffbdceceL,
        0xff80758aL to 0xffcab4c6L, 0xff72847aL to 0xffbed0b9L)
    val (a, b) = tones[Math.floorMod(key.hashCode(), tones.size)]
    if (dark) return listOf(Color(a).copy(alpha = .72f), Color(b).copy(alpha = .49f))
    return listOf(Color(a), Color(b))
}

@Composable
fun PageTitle(title: String, subtitle: String = "", action: (@Composable () -> Unit)? = null) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.headlineMedium,
                fontWeight = FontWeight.Bold,
            )
            if (subtitle.isNotBlank())
                Text(
                    subtitle,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
        }
        action?.invoke()
    }
}

@Composable
fun Notice(text: String) {
    Text(text, Modifier.padding(16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
fun Choice(
    label: String,
    current: String,
    options: List<Pair<String, String>>,
    change: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton({ open = true }) {
            Text(
                "$label · ${options.firstOrNull {it.first==current}?.second ?: current}",
                maxLines = 1,
            )
            Icon(Icons.Rounded.ExpandMore, null)
        }
        DropdownMenu(open, { open = false }) {
            options.forEach { (key, title) ->
                DropdownMenuItem(
                    text = { Text(title) },
                    onClick = {
                        change(key)
                        open = false
                    },
                )
            }
        }
    }
}
