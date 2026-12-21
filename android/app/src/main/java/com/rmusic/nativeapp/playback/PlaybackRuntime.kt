package com.rmusic.nativeapp.playback

import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.media3.common.*
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.*
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.ContentMetadata
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.*
import androidx.media3.exoplayer.audio.*
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import com.rmusic.core.*
import com.rmusic.media.*
import com.rmusic.nativeapp.AppGraph
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import org.json.JSONObject

internal const val PlaybackSampleElapsed = "client_playback_sample_elapsed"

data class Playing(
    val track: Track? = null,
    val position: Double = 0.0,
    val playing: Boolean = false,
    val buffering: Boolean = false,
    val error: String = "",
    val transport: String = "",
    val cached: Boolean = false,
    val decoder: String = "",
    val output: JSONObject = JSONObject(),
)

@UnstableApi
class PlaybackRuntime(private val graph: AppGraph) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val mutable = MutableStateFlow(Playing())
    val state = mutable.asStateFlow()
    private val zoneState = MutableStateFlow<List<JSONObject>>(emptyList())
    val zones = zoneState.asStateFlow()
    private val lyricUpdates = MutableSharedFlow<String>(extraBufferCapacity = 1)
    val lyricSelections = lyricUpdates.asSharedFlow()
    private val lyricArrivals = MutableSharedFlow<String>(extraBufferCapacity = 16)
    val lyricAvailable = lyricArrivals.asSharedFlow()
    private val artistUpdates = MutableSharedFlow<String>(extraBufferCapacity = 4)
    val artistProfileUpdates = artistUpdates.asSharedFlow()
    private val collectionUpdates = MutableStateFlow(0L)
    val collectionRevision = collectionUpdates.asStateFlow()
    private val groupUpdates = MutableStateFlow(0L)
    val groupRevision = groupUpdates.asStateFlow()
    private val endpointState = MutableStateFlow<Map<String, JSONObject>>(emptyMap())
    val outputEndpoints = endpointState.asStateFlow()
    private var endpointRefresh: Job? = null
    private val labelState = MutableStateFlow<Map<String, String>>(emptyMap())
    val outputLabels = labelState.asStateFlow()
    private var labelRefresh: Job? = null
    private val selection = MutableStateFlow("")
    val selectedZone = selection.asStateFlow()
    private var selectionNamespace: String? = null
    private var pendingSelection: String? = null
    private var zonesLoaded = false
    private var endpointsLoaded = false
    private var socket: EndpointSocket? = null
    private var monitor: EndpointSocket? = null
    private var remoteRefresh: Job? = null
    private var remoteStateAt = 0L
    private var remoteRefreshAt = 0L
    private var remoteTiming = CoreProgressTiming()
    private var creatingZone = false
    private var localRequests = 0
    private var authorizedTransport = false
    @Volatile var foreground = false
        set(value) {
            if (field == value) return
            field = value
            if (value) api?.takeIf { authorizedTransport }?.let(::openTransport)
            else trimIdleTransport()
        }

    internal fun trimIdleTransport() {
        if (foreground) return
        closeMonitor()
        if (graph.preferences.backgroundControl || preparingSource || sourceRecovery?.isActive == true || localRequests > 0 ||
            PlaybackService.current.get()?.awaitingPlayback == true ||
            player?.playWhenReady == true && activeMedia.isNotBlank()) return
        socket?.close()
        socket = null
    }

    private var lastSignal = ""
    private var lastReport = 0L
    private var readyToReport = false
    private var playerSignature = ""
    var onPlayerChanged: ((ExoPlayer) -> Unit)? = null
    private var api: CoreApi? = null
    private var preparing: Job? = null
    internal val preparingSource: Boolean get() = preparing?.isActive == true
    private var idleRelease: Job? = null
    private var lastStateSignature = ""
    private var reporting: Job? = null
    private var generation = 0L
    private var command = JSONObject()
    private val cursor = PlaybackCursor()
    private var sourceRecovery: Job? = null
    private var bufferedResume = 0L
    private var cacheKey: String? = null
    private var livePlan: StreamPlan? = null
    private var activeMedia = ""
    private var ended = ""
    private var offline: MediaCache.Entry? = null
    private var requestedCache: MediaCache.Entry? = null
    private var currentCache: MediaCache.Entry? = null
    private var absoluteTimeline = false
    private var retry = 0
    @Volatile private var pcmFallback = false
    var player: ExoPlayer? = null
        private set

    private val manager = graph.application.getSystemService(AudioManager::class.java)
    private val interruption = InterruptionMonitor(manager, scope, graph.devices::bluetoothReady) {
        val p = player
        if (p != null && !p.playWhenReady && p.playbackState == Player.STATE_READY &&
            activeMedia.isNotBlank() && activeMedia == p.currentMediaItem?.mediaId &&
            command.optBoolean("paused") && PlaybackService.current.get() != null) {
            scope.launch {
                try { localControl("play", fromMediaSession = true) }
                catch (e: CancellationException) { throw e }
                catch (_: Exception) { PlaybackService.current.get()?.finishPreparation() }
            }
        }
    }

    private fun interrupted(voiceRoute: Boolean) {
        val p = player ?: return
        if (!readyToReport || activeMedia.isBlank() || p.currentMediaItem?.mediaId != activeMedia) return
        if (voiceRoute) {
            if (!p.playWhenReady) return
            p.pause()
        }
        command.put("paused", true)
        tick()
        report("paused", force = true)
        releaseWhenIdle(interrupted = true)
        interruption.begin(voiceRoute)
    }

    private val deviceChanges =
        object : AudioDeviceCallback() {
            override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) {
                interruption.changed()
            }
            override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) {
                val lostHeadphones = removed.any { it.type == AudioDeviceInfo.TYPE_BLUETOOTH_A2DP ||
                    it.type == AudioDeviceInfo.TYPE_BLE_HEADSET || it.type == AudioDeviceInfo.TYPE_WIRED_HEADPHONES ||
                    it.type == AudioDeviceInfo.TYPE_WIRED_HEADSET || it.type == AudioDeviceInfo.TYPE_USB_HEADSET }
                if (lostHeadphones && manager.mode == AudioManager.MODE_NORMAL) interruption.cancel()
                else interruption.changed()
                if (
                    removed.any { it.id == graph.preferences.policy.value.deviceId } &&
                        player != null
                ) {
                    player?.stop()
                    mutable.value = mutable.value.copy(playing = false, error = "所选输出已断开，请选择设备后继续")
                    scope.launch { runCatching { localControl("pause") } }
                }
            }
        }

    init {
        graph.devices.onVoiceRoute = { interrupted(voiceRoute = true) }
        manager.registerAudioDeviceCallback(deviceChanges, Handler(Looper.getMainLooper()))
    }

    fun accountOnly(next: CoreApi) {
        api = next
    }

    fun connect(next: CoreApi, routeChanged: Boolean = false) {
        if (api === next && authorizedTransport) {
            if (foreground || graph.preferences.backgroundControl) openTransport(next)
            networkChanged(routeChanged)
            return
        }
        val namespace = next.session.cacheNamespace
        if (selectionNamespace != namespace) {
            remoteTiming = CoreProgressTiming()
            labelRefresh?.cancel()
            labelState.value = emptyMap()
            selectionNamespace = namespace
            pendingSelection = graph.preferences.lastPlaybackZone(namespace)
            selection.value = ""
            zonesLoaded = false
            endpointsLoaded = false
        }
        socket?.close()
        socket = null
        closeMonitor()
        api = next
        authorizedTransport = true
        if (foreground || graph.preferences.backgroundControl) openTransport(next)
    }

    private fun openTransport(next: CoreApi) {
        if (foreground && graph.preferences.backgroundControl && PlaybackService.current.get() == null)
            runCatching { PlaybackService.requestRemoteControl(graph.application) }
                .onFailure { graph.report(it.message ?: "无法打开后台远程控制") }
        if (socket == null) openEndpoint(next)
        if (foreground && monitor == null) openMonitor(next)
        if (foreground) { refreshOutputEndpoints(); refreshOutputLabels() }
        ensureZone(next)
    }

    fun setBackgroundControl(enabled: Boolean) {
        if (enabled) PlaybackService.requestRemoteControl(graph.application)
        graph.preferences.backgroundControl = enabled
        if (!enabled) PlaybackService.current.get()?.updateRemotePolicy()
        trimIdleTransport()
    }

    fun mixWithOtherApps(enabled: Boolean) {
        interruption.cancel()
        graph.preferences.mixWithOtherApps = enabled
        player?.setAudioAttributes(musicAudioAttributes, !enabled)
    }

    private val musicAudioAttributes = AudioAttributes.Builder()
        .setUsage(C.USAGE_MEDIA)
        .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
        .build()

    private fun refreshOutputLabels() {
        val core = api ?: return
        labelRefresh?.cancel()
        labelRefresh = scope.launch {
            // Coalesce the inventory and endpoint notifications from a single rename.
            delay(150)
            try {
                val names = core.request("devices").outputLabels()
                if (api === core && isActive) labelState.value = names
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                // Keep the last successful labels for this Core during transient errors.
            }
        }
    }

    fun refreshOutputEndpoints() {
        val core = api ?: return
        endpointRefresh?.cancel()
        endpointRefresh = scope.launch {
            val items = try {
                core.request("endpoints").rows()
            } catch (failure: Exception) {
                if (failure is CancellationException) throw failure
                return@launch
            }
            if (api !== core) return@launch
            endpointState.value = items
                .filter { it.text("id").isNotBlank() && it.text("id") != "browser-local" }
                .associate { endpoint ->
                    val id = endpoint.text("id")
                    val previous = endpointState.value[id]
                    val telemetry = previous?.optJSONObject("device_telemetry")
                    if (endpoint.optBoolean("online") && previous?.opt("stream_epoch") == endpoint.opt("stream_epoch") &&
                        telemetry != null && telemetry.optLong("reported_at_ms") > endpoint.child("device_telemetry").optLong("reported_at_ms"))
                        endpoint.put("device_telemetry", telemetry)
                    val latest = previous?.optJSONObject("playback")
                    if (latest != null && latest.optLong("reported_at") > endpoint.child("playback").optLong("reported_at"))
                        endpoint.put("playback", latest)
                    id to endpoint
                }
            endpointsLoaded = true
            resolvePlaybackZone()
        }
    }

    fun selectZone(id: String) {
        if (id.isBlank()) return
        pendingSelection = null
        if (selection.value == id) return
        selection.value = id
        remoteStateAt = 0L
        remoteRefreshAt = 0L
        selectionNamespace?.let { graph.preferences.rememberPlaybackZone(it, id.takeUnless { it == "offline" }) }
    }

    private fun updateZones(rows: List<JSONObject>) {
        val received = SystemClock.elapsedRealtime()
        val before = zoneState.value.associateBy { it.text("id") }
        zoneState.value = rows.map { zone -> stampProgress(zone, before[zone.text("id")], received) }
        zonesLoaded = true
        resolvePlaybackZone()
        remoteStateAt = received
    }

    private fun stampProgress(zone: JSONObject, previous: JSONObject?, received: Long): JSONObject {
        val reported = zone.optLong("updated_at")
        val priorSample = previous?.takeIf {
            it.text("playback_id") == zone.text("playback_id") && it.optLong("updated_at") == reported
        }?.optLong(PlaybackSampleElapsed, -1L)?.takeIf { it >= 0 }
        return zone.put(PlaybackSampleElapsed, priorSample ?: remoteTiming.sampleTime(reported, received))
    }

    private fun resolvePlaybackZone() {
        if (!zonesLoaded || selection.value == "offline") return
        val rows = zoneState.value
        val local = rows.firstOrNull { it.text("endpoint_id") == graph.preferences.endpointId }?.text("id")
        val requested = selection.value.ifBlank { pendingSelection.orEmpty() }
        if (requested.isNotBlank() && requested != local) {
            if (!endpointsLoaded) return
            val remote = rows.firstOrNull { it.text("id") == requested }
            if (remote != null && endpointState.value[remote.text("endpoint_id")]?.optBoolean("online") == true) {
                selectZone(requested)
                return
            }
        }
        if (local != null) selectZone(local)
    }

    private fun openEndpoint(next: CoreApi) {
        val endpoint =
            json(
                "id" to graph.preferences.endpointId,
                "name" to graph.preferences.clientName,
                "kind" to "android",
                "bridge_version" to "1.0.0",
                "platform" to "android",
                "online" to true,
                "capabilities" to
                    json(
                        "pcm" to true,
                        "http_pull" to true,
                        "playback_instance" to true,
                        "media_url_api_relative" to true,
                        "continuous_pcm" to false,
                        "continuous_recovery" to false,
                        "buffered_android_resume" to true,
                        "group_start_v1" to false,
                        "group_output_v2" to false,
                        "strict_sync" to false,
                        "dsp" to false,
                        "host_clock_v1" to false,
                    ),
            )
        socket =
            EndpointSocket(
                    next,
                    endpoint,
                    onCommand = { v ->
                        when (v.text("type")) {
                            "registered" -> {
                                val stamp = generation
                                val instance = activeMedia
                                val local = try {
                                    next.request("zones").rows().firstOrNull {
                                        it.text("endpoint_id") == graph.preferences.endpointId
                                    }
                                } catch (e: IOException) {
                                    null
                                }
                                val sameInstance = instance.isNotBlank() && instance == activeMedia
                                if (stamp != generation && !sameInstance || localRequests != 0 || offline != null || local == null)
                                    return@EndpointSocket
                                val remoteId = local.text("playback_id")
                                if (remoteId.isNotBlank() && remoteId == activeMedia) {
                                    if (local.text("status") == "paused" && !interruption.pending) {
                                        command.put("paused", true)
                                        player?.pause()
                                        releaseWhenIdle()
                                    }
                                    reportAfterReconnect()
                                } else if (local.text("status") == "playing" && remoteId.isNotBlank()) {
                                    start(
                                        json(
                                            "type" to "play",
                                            "zone_id" to local.text("id"),
                                            "playback_id" to remoteId,
                                            "track" to local.child("track"),
                                            "position" to local.optDouble("position"),
                                        )
                                    )
                                } else if (v.optBoolean("buffered_android_resume") && activeMedia.isNotBlank() &&
                                    local.text("id") == command.text("zone_id")) {
                                    socket?.send(json(
                                        "type" to "resume_buffered", "request_id" to ++bufferedResume,
                                        "zone_id" to local.text("id"), "playback_id" to activeMedia,
                                        "track_id" to mutable.value.track?.id, "position" to position(),
                                        "status" to if (command.optBoolean("paused")) "paused" else "playing",
                                    ))
                                }
                            }
                            "buffered_resume_result" -> {
                                if (v.optLong("request_id", -1) == bufferedResume &&
                                    activeMedia.isNotBlank() && v.text("playback_id") == activeMedia && offline == null) {
                                    if (v.optBoolean("applied")) reportAfterReconnect()
                                    else {
                                        checkpoint()
                                        cancelPreparation()
                                        stopPlayer(clearItem = false)
                                        mutable.value = mutable.value.copy(playing = false, buffering = false)
                                    }
                                }
                            }
                            "play" -> {
                                interruption.cancel()
                                val same = activeMedia.isNotBlank() && activeMedia == v.text("playback_id") && ended != activeMedia
                                if (same && (preparingSource || sourceRecovery?.isActive == true ||
                                    readyToReport && player?.playbackState != Player.STATE_IDLE)) {
                                    command.put("paused", v.optBoolean("paused"))
                                    player?.playWhenReady = !command.optBoolean("paused")
                                } else {
                                    if (same) v.put("position", maxOf(position(), v.optDouble("position", 0.0)))
                                    start(v)
                                }
                            }
                            "seek" -> start(v)
                            "pause" -> {
                                interruption.cancel()
                                command.put("paused", true)
                                player?.pause()
                                tick()
                                releaseWhenIdle()
                            }
                            "stop" -> {
                                cancelPreparation()
                                stopPlayer()
                                mutable.value =
                                    mutable.value.copy(playing = false, buffering = false)
                                tick()
                            }
                            "volume",
                            "mute" -> {
                                graph.devices.volume(
                                    if (v.optBoolean("muted")) 0f
                                    else v.optDouble("volume", 1.0).toFloat()
                                )
                                tick()
                            }
                            "session_expired" -> {
                                cancelPreparation()
                                stopPlayer()
                                graph.sessionExpired()
                            }
                            "remove_endpoint" -> {
                                disconnect()
                                graph.report("此播放设备已被Core移除")
                            }
                        }
                    },
                )
                .also { it.connect() }
    }

    private fun openMonitor(next: CoreApi) {
        monitor =
            EndpointSocket(
                    next,
                    JSONObject(),
                    { event ->
                        when (event.text("type")) {
                            "connection_info" -> graph.syncRoutes(next, refresh = true)
                            "route_unreachable" -> graph.reselectRoute(next)
                            "connection_ready", "resync" -> {
                                lyricArrivals.tryEmit("")
                                graph.syncRoutes(next)
                                collectionUpdates.value++
                                groupUpdates.value++
                                refreshOutputEndpoints()
                                refreshOutputLabels()
                                if (event.text("type") == "resync") refreshRemoteZone(next)
                            }
                            "playlists" -> collectionUpdates.value++
                            "device_groups" -> groupUpdates.value++
                            "zones" -> {
                                val rows =
                                    event.optJSONArray("data")?.objects()
                                        ?: event.child("data").optJSONArray("items")?.objects()
                                if (rows != null) updateZones(rows) else refreshRemoteZone(next)
                            }
                            "zones_changed" -> refreshRemoteZone(next)
                            "zone_progress" -> {
                                val data = event.child("data")
                                val received = SystemClock.elapsedRealtime()
                                val reported = data.optLong("updated_at")
                                val sampleTime = remoteTiming.observe(reported, received)
                                val selected = zoneState.value.firstOrNull { it.text("id") == selection.value }
                                if (selected != null && selected.text("id") == data.text("id") &&
                                    reported >= selected.optLong("updated_at")) {
                                    if (selected.text("playback_id") != data.text("playback_id")) refreshRemoteZone(next)
                                    else if (selected.optDouble("position") != data.optDouble("position") ||
                                        selected.text("status") != data.text("status")) remoteStateAt = received
                                }
                                zoneState.value =
                                    zoneState.value.map { z ->
                                        if (
                                            z.text("id") == data.text("id") &&
                                                z.text("playback_id") == data.text("playback_id") &&
                                                reported >= z.optLong("updated_at")
                                        )
                                            JSONObject(z, z.keys().asSequence().toList().toTypedArray())
                                                .put("position", data.optDouble("position"))
                                                .put("status", data.text("status"))
                                                .put("updated_at", reported)
                                                .put(PlaybackSampleElapsed, sampleTime)
                                        else z
                                    }
                            }
                            "lyric_available" -> {
                                val track = event.child("data").text("track_id")
                                if (track.isNotBlank()) lyricArrivals.tryEmit(track)
                            }
                            "lyric_selection" -> {
                                val track = event.child("data").text("track_id")
                                if (track.isNotBlank()) lyricUpdates.tryEmit(track)
                            }
                            "lyric_settings" -> lyricUpdates.tryEmit("")
                            "library" -> {
                                val data = event.child("data")
                                val artist = data.text("artist_id")
                                if (artist.isNotBlank() && data.text("reason") in setOf("artist_profile", "artist_artwork"))
                                    artistUpdates.tryEmit(artist)
                            }
                            "devices" -> refreshOutputLabels()
                            "device_telemetry" -> {
                                val data = event.child("data")
                                val id = data.text("endpoint_id")
                                val state = data.child("state")
                                val endpoint = endpointState.value[id]
                                if (endpoint != null && endpoint.optBoolean("online") &&
                                    state.optLong("reported_at_ms") > endpoint.child("device_telemetry").optLong("reported_at_ms"))
                                    acceptEndpointField(id, "device_telemetry", state)
                            }
                            "device_volume" -> {
                                val data = event.child("data")
                                data.optJSONObject("state")?.let { acceptDeviceVolume(data.text("endpoint_id"), it) }
                            }
                            "endpoint_signal" -> {
                                val data = event.child("data")
                                val id = data.text("endpoint_id")
                                val playback = data.child("playback")
                                val previous = endpointState.value[id]?.child("playback")
                                if (previous?.text("core_playback_id") != playback.text("core_playback_id") ||
                                    previous?.text("track_id") != playback.text("track_id") ||
                                    previous?.optJSONObject("signal_path")?.toString() != playback.optJSONObject("signal_path")?.toString())
                                    acceptEndpointField(id, "playback", playback)
                            }
                            "zone_preparing" -> {
                                val data = event.child("data")
                                if (data.text("zone_id") == selection.value) remoteStateAt = SystemClock.elapsedRealtime()
                                zoneState.value = zoneState.value.map { z ->
                                    if (z.text("id") == data.text("zone_id"))
                                        JSONObject(z, z.keys().asSequence().toList().toTypedArray())
                                            .put("preparing", data.optJSONObject("preparing"))
                                    else z
                                }
                            }
                            "endpoints" -> {
                                refreshOutputEndpoints()
                                if (
                                    !creatingZone &&
                                        zoneState.value.none {
                                            it.text("endpoint_id") == graph.preferences.endpointId
                                        }
                                )
                                    ensureZone(next)
                            }
                            "session_expired" -> graph.sessionExpired()
                        }
                    },
                    eventsOnly = true,
                )
                .also { it.connect() }
    }

    suspend fun followRemotePlayback(next: CoreApi) {
        while (currentCoroutineContext().isActive) {
            val zone = zoneState.value.firstOrNull { it.text("id") == selection.value }
            if (zone != null) {
                val moving = zone.text("status") == "playing" || zone.optJSONObject("preparing") != null
                val staleAfter = if (moving) 3_000L else 8_000L
                val now = SystemClock.elapsedRealtime()
                if (now - maxOf(remoteStateAt, remoteRefreshAt) >= staleAfter ||
                    moving && now - remoteRefreshAt >= 8_000L)
                    refreshRemoteZone(next)
            }
            delay(1_000)
        }
    }

    private fun refreshRemoteZone(next: CoreApi) {
        if (remoteRefresh?.isActive == true) return
        val id = selection.value
        val zones = zoneState.value
        val before = zones.firstOrNull { it.text("id") == id } ?: return
        if (api !== next || before.text("endpoint_id") == graph.preferences.endpointId || id == "offline") return
        remoteRefreshAt = SystemClock.elapsedRealtime()
        remoteRefresh = scope.launch {
            try {
                val snapshot = withTimeoutOrNull(2_500) { next.request("zones?view=state") }
                if (snapshot == null) {
                    Log.d("RMusicRemoteState", "状态补读超时")
                    return@launch
                }
                val fresh = snapshot.rows().firstOrNull { it.text("id") == id } ?: return@launch
                if (api !== next || selection.value != id || !foreground) return@launch
                val current = zoneState.value.firstOrNull { it.text("id") == id } ?: return@launch
                if (current !== before && current.optLong("updated_at") >= fresh.optLong("updated_at")) return@launch
                val queue = current.optJSONArray("queue")
                if (queue != null && queue.length() == fresh.optInt("queue_length", -1) &&
                    current.optLong("queue_revision") == fresh.optLong("queue_revision")) fresh.put("queue", queue)
                val received = SystemClock.elapsedRealtime()
                stampProgress(fresh, current, received)
                zoneState.value = zoneState.value.map { if (it.text("id") == id) fresh else it }
                remoteStateAt = received
                Log.d("RMusicRemoteState", "音区状态已补读，进度 ${fresh.optDouble("position").toInt()} 秒")
            } catch (error: CancellationException) {
                throw error
            } catch (error: CoreFailure) {
                if (error.status == 401) graph.sessionExpired()
                Log.d("RMusicRemoteState", "状态补读返回 ${error.status}")
            } catch (_: IOException) {
                Log.d("RMusicRemoteState", "状态补读暂不可用")
            }
        }
    }

    private fun closeMonitor() {
        monitor?.close()
        monitor = null
        remoteRefresh?.cancel()
        remoteRefresh = null
    }

    private fun updateTicker() {
        val p = player
        val moving = p != null && (p.isPlaying ||
            p.playWhenReady && p.playbackState == Player.STATE_BUFFERING) && activeMedia.isNotBlank()
        if (!moving) {
            reporting?.cancel()
            reporting = null
            return
        }
        if (reporting?.isActive == true) return
        reporting = scope.launch {
            while (isActive) {
                delay(if (foreground) 1000 else 3000)
                tick()
            }
        }
    }

    private fun ensureZone(next: CoreApi) {
        if (creatingZone) return
        creatingZone = true
        scope.launch {
            try {
                repeat(12) {
                    if (api !== next) return@launch
                    val list = next.request("zones").rows()
                    if (api !== next) return@launch
                    updateZones(list)
                    val local = list.firstOrNull {
                        it.text("endpoint_id") == graph.preferences.endpointId
                    }
                    if (local != null) return@launch
                    val endpoints = next.request("endpoints").rows()
                    if (endpoints.any { it.text("id") == graph.preferences.endpointId }) {
                        val z =
                            next.request(
                                "zones",
                                "POST",
                                json(
                                    "name" to graph.preferences.clientName,
                                    "endpoint_id" to graph.preferences.endpointId,
                                ),
                            )
                        if (api === next) updateZones((zoneState.value + z).distinctBy { it.text("id") })
                        return@launch
                    }
                    delay(500)
                }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
            } finally {
                creatingZone = false
            }
        }
    }

    fun offerCache(entry: MediaCache.Entry) {
        requestedCache = entry
    }

    suspend fun playCached(
        entry: MediaCache.Entry,
        position: Double = 0.0,
        forceOffline: Boolean = false,
    ) {
        val account = graph.api.value ?: error("请先登录缓存所属的Core账号")
        require(entry.namespace == account.session.cacheNamespace) { "此缓存属于其他Core账号" }
        if (api == null) api = account
        admitLocalPlayback()
        updateTicker()
        val local =
            zones.value.firstOrNull { it.text("endpoint_id") == graph.preferences.endpointId }
        if (!forceOffline && socket?.online?.value == true && local != null) {
            selectZone(local.text("id"))
            requestedCache = entry
            try {
                if (position <= 0.0) play(listOf(entry.track))
                else {
                    localRequests++
                    try {
                        account.command(local.text("id"), "pause")
                        account.request(
                            "zones/${pathId(local.text("id"))}/queue",
                            "PUT",
                            json(
                                "track_ids" to org.json.JSONArray(listOf(entry.track.id)),
                                "queue_index" to 0,
                            ),
                        )
                        account.command(local.text("id"), "seek", json("position" to position))
                        account.command(local.text("id"), "play")
                    } finally {
                        localRequests--
                    }
                }
            } catch (e: Exception) {
                requestedCache = null
                throw e
            }
            return
        }
        val zone =
            json(
                "id" to "offline",
                "name" to "本机缓存",
                "endpoint_id" to graph.preferences.endpointId,
                "track" to entry.track.raw,
                "queue" to org.json.JSONArray(listOf(entry.track.raw)),
                "status" to "playing",
            )
        zoneState.value = zones.value.filter { it.text("id") != "offline" } + zone
        selectZone("offline")
        start(
            json(
                "track" to entry.track.raw,
                "zone_id" to "offline",
                "playback_id" to "offline-${java.util.UUID.randomUUID()}",
                "position" to position,
            ),
            cachedEntry = entry,
        )
    }

    fun rename(name: String) {
        socket?.rename(name)
        lastSignal = ""
    }

    suspend fun localControl(action: String, body: JSONObject = JSONObject(), fromMediaSession: Boolean = false) {
        if (action in setOf("play","pause","stop","next","previous","seek")) interruption.cancel()
        if (startsLocalPlayback(action)) admitLocalPlayback(fromMediaSession)
        if (offline != null) {
            offlineControl(action, body)
            return
        }
        val zone =
            command.text("zone_id").ifBlank {
                zones.value
                    .firstOrNull { it.text("endpoint_id") == graph.preferences.endpointId }
                    ?.text("id")
                    .orEmpty()
            }
        require(zone.isNotBlank()) { "本机音区尚未准备好" }
        if (pauseWhileDisconnected(zone, action)) return
        localRequests++
        try {
            if (startsLocalPlayback(action)) awaitLocalPipe(zone)
            api?.command(zone, action, body) ?: error("Core未连接")
        } finally {
            localRequests--
        }
    }

    private fun startsLocalPlayback(action: String) =
        action == "play" || action == "seek" || action == "next" || action == "previous"

    private fun pauseWhileDisconnected(zone: String, action: String): Boolean {
        if (action != "pause" || zone != command.text("zone_id") || activeMedia.isBlank() ||
            (socket?.online?.value == true && graph.connectivity.online())) return false
        command.put("paused", true)
        sourceRecovery?.cancel()
        sourceRecovery = null
        player?.pause()
        mutable.value = mutable.value.copy(playing = false, buffering = false, error = "")
        releaseWhenIdle()
        return true
    }

    private suspend fun admitLocalPlayback(fromMediaSession: Boolean = false) =
        PlaybackService.requirePlayback(graph.application, visible = foreground || fromMediaSession)

    suspend fun control(action: String, body: JSONObject = JSONObject()) {
        if (action in setOf("play","pause","stop","next","previous","seek") &&
            (selectedZone.value == "offline" || isLocalZone(selectedZone.value))) interruption.cancel()
        if (selectedZone.value == "offline") {
            if (startsLocalPlayback(action)) admitLocalPlayback()
            offlineControl(action, body)
            return
        }
        val target = selectedZone.value.takeIf { it.isNotBlank() } ?: error("正在准备播放设备，请稍候")
        if (pauseWhileDisconnected(target, action)) return
        if (startsLocalPlayback(action) && isLocalZone(target)) {
            admitLocalPlayback()
            localRequests++
            try {
                awaitLocalPipe(target)
                api?.command(target, action, body) ?: error("Core未连接")
            } finally { localRequests-- }
        } else {
            api?.command(target, action, body) ?: error("Core未连接")
        }
    }

    suspend fun setPlaybackMode(zone: String, body: JSONObject) {
        val core = requireNotNull(api) { "Core 未连接" }
        val updated = core.request("zones/${pathId(zone)}", "PATCH", body)
        if (api !== core) return
        acceptZoneFields(zone, updated, "repeat", "shuffle")
    }

    suspend fun setOutputVolume(zoneId: String, level: Double) {
        if (zoneId == "offline") {
            requireNotNull(player) { "本机播放器未打开" }.volume = level.toFloat()
            return
        }
        val core = requireNotNull(api) { "Core 未连接" }
        val zone = requireNotNull(zones.value.firstOrNull { it.text("id") == zoneId }) { "播放设备已移除" }
        val endpointId = zone.text("endpoint_id")
        require(!endpointId.startsWith("group-")) { "请逐台调整设备音量" }
        val endpoint = endpointState.value[endpointId]
        require(endpoint?.optBoolean("online") == true) { "设备离线" }
        when (endpoint.child("output_config").text("volume_control")) {
            "fixed" -> error("此输出使用固定音量")
            "device" -> {
                require(endpoint.child("device_volume").optBoolean("supported")) { "此输出无法调节硬件音量" }
                val state = core.request("outputs/${pathId(endpointId)}/volume", "PUT", json("value" to level))
                if (api === core) acceptDeviceVolume(endpointId, state)
            }
            else -> {
                val updated = core.request("zones/${pathId(zoneId)}", "PATCH", json("volume" to level))
                if (api === core) acceptZoneFields(zoneId, updated, "volume", "muted")
            }
        }
    }

    private fun acceptDeviceVolume(id: String, state: JSONObject) {
        acceptEndpointField(id, "device_volume", state)
    }

    private fun acceptEndpointField(id: String, key: String, value: JSONObject) {
        val endpoint = endpointState.value[id] ?: return
        val updated = JSONObject(endpoint, endpoint.keys().asSequence().toList().toTypedArray()).put(key, value)
        endpointState.value = endpointState.value + (id to updated)
    }

    private fun acceptZoneFields(zone: String, updated: JSONObject, vararg keys: String) {
        zoneState.value = zoneState.value.map { current ->
            if (current.text("id") != zone) current else JSONObject(current, current.keys().asSequence().toList().toTypedArray()).apply {
                for (key in keys) if (updated.has(key)) put(key, updated.opt(key))
            }
        }
    }

    private val sleepDeadline = MutableStateFlow(0L)
    val sleepUntil = sleepDeadline.asStateFlow()
    private var sleepJob: Job? = null

    fun sleepAfter(minutes: Int) {
        sleepJob?.cancel()
        sleepDeadline.value = 0
        if (minutes == 0) return
        val target = selectedZone.value
        val current = api
        val wait = minutes * 60_000L
        sleepDeadline.value = android.os.SystemClock.elapsedRealtime() + wait
        sleepJob = scope.launch {
            delay(wait)
            sleepDeadline.value = 0
            runCatching {
                if (target == "offline") {
                    if (offline != null) offlineControl("pause", JSONObject())
                } else current?.command(target, "pause", JSONObject())
            }.onFailure { graph.report(it.message ?: "睡眠定时执行失败") }
        }
    }

    private fun offlineControl(action: String, body: JSONObject) {
        when (action) {
            "play" -> {
                if (
                    player == null ||
                        activeMedia.isBlank() ||
                        player?.playbackState == Player.STATE_IDLE ||
                        player?.playbackState == Player.STATE_ENDED
                )
                    start(
                        JSONObject(command.toString())
                            .put(
                                "position",
                                if (player?.playbackState == Player.STATE_ENDED) 0.0 else position(),
                            ).put("paused", false),
                        cachedEntry = offline,
                    )
                else {
                    command.put("paused", false)
                    player?.play()
                }
            }
            "pause" -> {
                command.put("paused", true)
                player?.pause()
                releaseWhenIdle()
            }
            "stop" -> {
                cancelPreparation()
                graph.history.sample(position(), player?.isPlaying == true, force = true)
                graph.history.finish("stop")
                graph.recovery.clear()
                stopPlayer()
            }
            "seek" -> {
                graph.history.sample(position(), player?.isPlaying == true, force = true)
                val position = body.optDouble("position").coerceAtLeast(0.0)
                cursor.reset(position)
                if (player == null) {
                    mutable.value = mutable.value.copy(position = position)
                } else player?.seekTo((position * 1000).toLong())
                graph.history.sample(
                    position,
                    player?.isPlaying == true,
                    reset = true,
                    force = true,
                )
            }
            else -> error("离线模式请从本机缓存选择歌曲")
        }
        tick()
        zoneState.value =
            zoneState.value.map {
                if (it.text("id") == "offline")
                    JSONObject(it.toString())
                        .put("status", if (player?.playWhenReady == true) "playing" else "paused")
                else it
            }
    }

    private fun isLocalZone(id: String) =
        zones.value.any { it.text("id") == id && it.text("endpoint_id") == graph.preferences.endpointId } ||
            id.isNotBlank() && id == command.text("zone_id") && id != "offline"

    private suspend fun awaitLocalPipe(zone: String) {
        if (!isLocalZone(zone)) return
        if (socket == null && authorizedTransport) api?.let(::openEndpoint)
        val link = socket ?: error("本机播放端尚未连接")
        withTimeout(10000) { link.online.filter { it }.first() }
    }

    suspend fun play(tracks: List<Track>, index: Int = 0, continuation: JSONObject? = null) {
        val target = selectedZone.value
        if (isLocalZone(target)) admitLocalPlayback()
        currentCache = null
        localRequests++
        try {
            awaitLocalPipe(target)
            api?.queue(target, tracks, index, continuation) ?: error("Core未连接")
        } finally {
            localRequests--
        }
    }

    suspend fun playAll(path: String, startingId: String? = null, occurrence: Int = 0) {
        val a = api ?: error("Core未连接")
        if (isLocalZone(selectedZone.value)) admitLocalPlayback()
        val result = mutableListOf<Track>()
        var offset = 0
        var total: Int? = null
        while (true) {
            val separator = if ('?' in path) '&' else '?'
            val page = a.request("$path${separator}limit=100&offset=$offset&view=compact")
            val rows = page.rows().map(::Track)
            val count = page.optInt("total", offset + rows.size)
            require(total == null || total == count) { "列表已变化，请刷新后再播放" }
            require(count <= 10000) { "播放列表超过一万首，请先筛选" }
            total = count
            // The queue request needs IDs only; do not retain biographies/artwork metadata for a
            // whole library.
            result.addAll(rows.map { Track(json("id" to it.id)) })
            offset += 100
            if (offset >= count) break
        }
        require(result.isNotEmpty()) { "没有可播放的曲目" }
        val index = if (startingId == null) 0 else result.indices.filter { result[it].id == startingId }
            .getOrNull(occurrence) ?: error("歌曲位置已变化，请刷新列表后再播放")
        play(result, index)
    }

    private fun start(
        value: JSONObject,
        resetRetry: Boolean = true,
        cachedEntry: MediaCache.Entry? = null,
    ) {
        val a = api ?: return
        val track = Track(value.child("track"))
        if (track.id.isBlank()) return
        val epoch = ++generation
        preparing?.cancel()
        idleRelease?.cancel()
        sourceRecovery?.cancel()
        sourceRecovery = null
        if (resetRetry) {
            retry = 0
            pcmFallback = false
        }
        if (offline != null) {
            graph.history.sample(position(), player?.isPlaying == true, force = true)
            graph.history.finish("replaced")
        }
        val offeredCache =
            cachedEntry
                ?: requestedCache?.takeIf { it.track.id == track.id }
                ?: currentCache?.takeIf { it.track.id == track.id }
        requestedCache = null
        offline = offeredCache?.takeIf { value.text("zone_id") == "offline" }
        if (offline != null) graph.history.begin(track)
        graph.recovery.dismiss()
        command = value
        readyToReport = false
        cursor.reset(value.optDouble("position", 0.0))
        val origin = cursor.position
        preparing = scope.launch(start = CoroutineStart.LAZY) {
            var host: PlaybackService? = null
            try {
                // Close old reads while retaining the media session through the source switch.
                stopPlayer(clearItem = false)
                activeMedia = value.text("playback_id")
                mutable.value = Playing(track, origin, buffering = true)
                host = admitLocalPlayback()
                val catalogTrack = if (offline != null) offline!!.track else
                    try { Track(a.request("library/tracks/${pathId(track.id)}")).takeIf { it.id == track.id } ?: track }
                    catch (e: IOException) { track }
                val coreTrack =
                    if (offline != null || catalogTrack.rate > 0) catalogTrack
                    else {
                        val info = withTimeoutOrNull(6000) {
                            try {
                                a.request("library/tracks/${pathId(track.id)}/audio-info")
                            } catch (_: IOException) { null }
                        }
                        val rate = info?.optInt("sample_rate") ?: 0
                        if (rate <= 0) catalogTrack
                        else Track(JSONObject(catalogTrack.raw.toString()).apply {
                            put("sample_rate", rate)
                            put("bit_depth", info!!.optInt("bit_depth", catalogTrack.bits))
                            put("format", info.text("format", catalogTrack.format))
                            put("channels", info.optInt("channels", catalogTrack.channels))
                        })
                    }
                val policy = graph.preferences.policy.value
                val wifi =
                    when (policy.networkMode) {
                        "wifi" -> true
                        "mobile" -> false
                        else -> graph.connectivity.unmeteredWifi()
                    }
                val caps = graph.devices.caps()
                val maxRate =
                    minOf(caps.maxRate, if (wifi) policy.wifiMaxRate else policy.mobileMaxRate)
                val maxBits =
                    minOf(caps.maxBits, if (wifi) policy.wifiMaxBits else policy.mobileMaxBits)
                fun compatible(e: MediaCache.Entry): Boolean {
                    val sameIdentity =
                        e.namespace == a.session.cacheNamespace &&
                            e.track.id == coreTrack.id &&
                            e.track.raw.text("recording_id") ==
                                coreTrack.raw.text("recording_id") &&
                            e.track.data.text("source_revision") ==
                                coreTrack.data.text("source_revision")
                    return sameIdentity &&
                        e.plan.rate <= maxRate &&
                        (caps.rates.isEmpty() || e.plan.rate in caps.rates) &&
                        e.plan.bits <= maxBits &&
                        (!graph.preferences.rawPcmCompatibility ||
                            e.plan.bits <= 16 ||
                            e.plan.codec == WireCodec.PCM) &&
                        (policy.outputMode != OutputMode.USB_BITPERFECT ||
                            e.plan.codec == WireCodec.PCM)
                }
                if (offline != null)
                    require(offeredCache != null && compatible(offeredCache)) {
                        "缓存格式超出当前输出或用户上限，请联网转换后再播放"
                    }
                var cache = offeredCache?.takeIf(::compatible)?.let { candidate ->
                    withContext(Dispatchers.IO) { graph.mediaCache.exact(candidate.key, candidate.namespace) }
                }
                require(offline == null || cache != null) { "这首歌的完整缓存已经被回收" }
                var plan = cache?.plan ?: PlaybackPolicy.choose(coreTrack, wifi, caps, policy)
                if (graph.preferences.rawPcmCompatibility && plan.bits > 16 && plan.codec != WireCodec.OPUS)
                    plan = plan.copy(codec = WireCodec.PCM)
                if (cache == null) {
                    val fullKey = plan.cacheKey(a.session.cacheNamespace, coreTrack.id, 0.0)
                    cache = withContext(Dispatchers.IO) { graph.mediaCache.exact(fullKey, a.session.cacheNamespace) }
                        ?.takeIf(::compatible)
                }
                if (cache == null && plan.codec == WireCodec.OPUS) {
                    cache =
                        withContext(Dispatchers.IO) {
                            MediaCache.preferredComplete(
                                graph.mediaCache.entries(a.session.cacheNamespace).filter(::compatible),
                                a.session.cacheNamespace,
                                coreTrack,
                                plan,
                                maxRate,
                                maxBits,
                                graph.preferences.rawPcmCompatibility,
                            )
                        }
                }
                val selectedCache = cache
                selectedCache?.let { plan = it.plan }
                val refreshed = selectedCache?.track ?: coreTrack
                if (
                    selectedCache == null &&
                        plan.codec == WireCodec.OPUS &&
                        !a.request("status").child("capabilities").optBoolean("mobile_opus_enabled")
                )
                    throw IOException("Core未允许Opus，请在Core设置启用，或选择不转码")
                android.util.Log.i(
                    "RMusicAudio",
                    "prepare codec=${plan.codec} rate=${plan.rate} bits=${plan.bits} network=${graph.preferences.policy.value.networkMode} opus=${graph.preferences.policy.value.mobileOpus}",
                )
                val existing =
                    if (selectedCache != null) "https://cached.invalid/${pathId(track.id)}"
                    else
                        a.url(
                            value.text("url").takeIf { it.startsWith("api/v1/media/") }
                                ?: a.mediaUrl(refreshed)
                        )
                if (epoch != generation) return@launch
                currentCache = selectedCache
                absoluteTimeline = plan.codec == WireCodec.ORIGINAL || selectedCache != null
                graph.devices.prepare(plan)
                val begin =
                    if (plan.codec == WireCodec.ORIGINAL || selectedCache != null) 0.0 else origin
                val key =
                    selectedCache?.key
                        ?: plan.cacheKey(a.session.cacheNamespace, refreshed.id, begin)
                val cached = selectedCache != null
                cacheKey = key
                graph.mediaCache.protect(key)
                livePlan = plan
                val upstream =
                    OkHttpDataSource.Factory(
                        a.http
                            .newBuilder()
                            .callTimeout(0, TimeUnit.SECONDS)
                            .readTimeout(30, TimeUnit.SECONDS)
                            .build()
                    )
                val factory = DataSource.Factory {
                    val cache =
                        CacheDataSource.Factory()
                            .setCache(graph.mediaCache.store)
                            .setCacheWriteDataSinkFactory {
                                PlaybackCacheSink(graph.mediaCache.store)
                            }
                            .setFlags(
                                CacheDataSource.FLAG_BLOCK_ON_CACHE or
                                    CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR
                            )
                            .setUpstreamDataSourceFactory(
                                if (selectedCache != null) null
                                else
                                    DataSource.Factory {
                                        ConfirmedSource(upstream.createDataSource(), plan)
                                    }
                            )
                            .createDataSource()
                    if (begin != 0.0 || cached) cache else CompletedSource(cache) { end ->
                        val length = ContentMetadata.getContentLength(graph.mediaCache.store.getContentMetadata(key))
                        val total = if (length != C.LENGTH_UNSET.toLong()) length else end
                        if (total > 0)
                            graph.mediaCache.completed(
                                key,
                                refreshed,
                                plan,
                                a.session.cacheNamespace,
                                total,
                            )
                    }
                }
                val p = ensurePlayer()
                activeMedia = value.text("playback_id")
                readyToReport = false
                ended = ""
                lastSignal = ""
                lastReport = 0
                val item =
                    MediaItem.Builder()
                        .setMediaId(activeMedia)
                        .setUri(plan.uri(existing, begin))
                        .setCustomCacheKey(key)
                        .setMediaMetadata(
                            MediaMetadata.Builder()
                                .setTitle(refreshed.title)
                                .setArtist(refreshed.artist)
                                .setAlbumTitle(refreshed.album)
                                .setDurationMs((refreshed.duration * 1000).toLong().takeIf { it > 0 })
                                .setArtworkUri(a.image(refreshed.cover)?.let(android.net.Uri::parse))
                                .build()
                        )
                        .build()
                p.setMediaSource(
                    DefaultMediaSourceFactory(factory).createMediaSource(item),
                    if (plan.codec == WireCodec.ORIGINAL || selectedCache != null)
                        (origin * 1000).toLong()
                    else 0L,
                )
                p.prepare()
                p.playWhenReady = !value.optBoolean("paused")
                readyToReport = true
                mutable.value =
                    mutable.value.copy(
                        track = refreshed,
                        cached = cached,
                        transport =
                            when (plan.codec) {
                                WireCodec.OPUS -> "Opus · ${plan.bitrate} kbps · 有损"
                                WireCodec.PCM -> "Core PCM · ${plan.rate} Hz · ${plan.bits} bit"
                                WireCodec.FLAC -> "Core FLAC · ${plan.rate} Hz · ${plan.bits} bit"
                                WireCodec.ORIGINAL -> "原格式直传"
                            },
                        error = "",
                    )
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                if (epoch == generation) {
                    val message = e.message ?: "音源暂时无法加载"
                    if (!retrySource(message, transientSourceFailure(e)))
                        fail(message, e is IOException && e !is CoreFailure)
                }
            } finally {
                if (epoch == generation) {
                    preparing = null
                    host?.sourceSettled()
                    trimIdleTransport()
                }
            }
        }
        preparing?.start()
    }

    fun ensurePlayer(): ExoPlayer {
        val settings = graph.preferences.policy.value
        val signature = "${settings.outputMode}:${settings.bufferSeconds}:${settings.deviceId}"
        player?.let {
            if (playerSignature == signature) return it
            it.release()
            player = null
        }
        playerSignature = signature
        val renderers =
            object : DefaultRenderersFactory(graph.application) {
                    override fun buildAudioSink(
                        context: android.content.Context,
                        enableFloatOutput: Boolean,
                        enableAudioOutputPlaybackParams: Boolean,
                    ): AudioSink {
                        val sink =
                            DefaultAudioSink.Builder(context)
                                .setEnableFloatOutput(
                                    graph.preferences.policy.value.outputMode !=
                                        OutputMode.TRACK_INTEGER
                                )
                                .setAudioTrackProvider(graph.devices.provider)
                                .build()
                        val routed =
                            if (
                                graph.preferences.policy.value.outputMode ==
                                    OutputMode.USB_BITPERFECT
                            )
                                ExactPcmSink(sink, graph.devices)
                            else sink
                        return object : ForwardingAudioSink(routed) {
                            override fun configure(
                                format: Format,
                                specifiedBufferSize: Int,
                                outputChannels: IntArray?,
                            ) {
                                val target = livePlan
                                if (
                                    target != null &&
                                        target.bits > OutputDevices.bits(format.pcmEncoding)
                                ) {
                                    pcmFallback = target.codec != WireCodec.PCM && offline == null
                                    throw AudioSink.ConfigurationException(
                                        "decoder_precision",
                                        format,
                                    )
                                }
                                scope.launch {
                                    mutable.value =
                                        mutable.value.copy(
                                            decoder =
                                                "PCM · ${format.sampleRate} Hz · ${OutputDevices.bits(format.pcmEncoding)} bit${if(format.pcmEncoding==C.ENCODING_PCM_FLOAT)"（Float32容器）" else ""}"
                                        )
                                }
                                super.configure(format, specifiedBufferSize, outputChannels)
                            }
                        }
                    }
                }
                .setEnableAudioFloatOutput(true)
        val budget = (graph.preferences.policy.value.bufferSeconds * 1000).coerceIn(5000, 60000)
        val p =
            ExoPlayer.Builder(graph.application, renderers)
                // Let Media3 sleep until the shared AudioTrack needs data.
                // The custom USB sink and hardware offload have their own timing.
                .experimentalSetDynamicSchedulingEnabled(
                    settings.outputMode != OutputMode.USB_BITPERFECT && settings.outputMode != OutputMode.OFFLOAD
                )
                .setLoadControl(
                    DefaultLoadControl.Builder()
                        .setBufferDurationsMs(minOf(8000, budget), budget, 1500, 4500)
                        .setTargetBufferBytes(16 * 1024 * 1024)
                        .build()
                )
                .build()
        p.setWakeMode(C.WAKE_MODE_LOCAL)
        p.setAudioAttributes(musicAudioAttributes, !graph.preferences.mixWithOtherApps)
        p.setHandleAudioBecomingNoisy(true)
        p.addListener(
            object : Player.Listener {
                override fun onEvents(player: Player, events: Player.Events) {
                    tick()
                    updateTicker()
                    trimIdleTransport()
                }

                override fun onIsPlayingChanged(isPlaying: Boolean) {
                    if (isPlaying && player === p) graph.devices.checkMusicRoute()
                }

                override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                    if (player !== p) return
                    if (playWhenReady) {
                        idleRelease?.cancel()
                        interruption.cancel()
                    } else if (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_FOCUS_LOSS) {
                        interrupted(voiceRoute = false)
                    } else if (reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY) {
                        interruption.cancel()
                        command.put("paused", true)
                        releaseWhenIdle()
                    }
                }

                override fun onPlaybackStateChanged(playbackState: Int) {
                    if (
                        playbackState == Player.STATE_ENDED &&
                            p.playbackState == Player.STATE_ENDED &&
                            readyToReport &&
                            activeMedia.isNotEmpty() &&
                            ended != activeMedia &&
                            p.currentMediaItem?.mediaId == activeMedia
                    ) {
                        val expected = mutable.value.track?.duration ?: 0.0
                        if (expected > 0 && position() + 1.5 < expected) {
                            val message = "音源在预期曲尾前中断，已保留播放位置"
                            if (!retrySource(message, true)) fail(message, true)
                            return
                        }
                        ended = activeMedia
                        if (offline != null) {
                            graph.history.sample(position(), false, force = true)
                            graph.history.finish("ended")
                        }
                        graph.recovery.clear()
                        report("ended")
                        mutable.value = mutable.value.copy(playing = false, buffering = false)
                    }
                }

                override fun onPlayerError(error: PlaybackException) {
                    if (p.currentMediaItem?.mediaId != activeMedia) return
                    if (pcmFallback && offline == null && livePlan?.codec != WireCodec.PCM) {
                        graph.preferences.rawPcmCompatibility = true
                        val old = JSONObject(command.toString()).put("position", position())
                        val epoch = generation
                        scope.launch { if (epoch == generation) start(old, false) }
                        return
                    }
                    val message = error.localizedMessage ?: "音频播放失败"
                    if (!retrySource(message, transientSourceFailure(error.cause)))
                        fail(message, error.errorCode in 2000..2999)
                }
            }
        )
        player = p
        onPlayerChanged?.invoke(p)
        return p
    }

    private fun releaseWhenIdle(interrupted: Boolean = false) {
        checkpoint()
        idleRelease?.cancel()
        val epoch = generation
        idleRelease = scope.launch {
            // Keep STATE_READY for controls during interruptions. Bound retained decoder memory.
            delay(if (interrupted) 300_000 else 30_000)
            if (epoch == generation && player?.playWhenReady != true) {
                val at = position()
                // Keep the last media item for the system card while releasing the source and mixer.
                stopPlayer(clearItem = false, keepInstance = true)
                mutable.value =
                    mutable.value.copy(position = at, playing = false, buffering = false)
            }
        }
    }

    internal fun position(): Double {
        val p = player
        if (p != null && readyToReport && activeMedia.isNotBlank() &&
            p.currentMediaItem?.mediaId == activeMedia && p.playbackState != Player.STATE_IDLE)
            cursor.observe(p.currentPosition, absoluteTimeline)
        return cursor.position
    }

    private fun transientSourceFailure(cause: Throwable?): Boolean = when (cause) {
        is CoreFailure -> cause.status in setOf(408, 429, 502, 503, 504)
        is HttpDataSource.InvalidResponseCodeException -> cause.responseCode in setOf(401, 403, 408, 429, 500, 502, 503, 504)
        is HttpDataSource.HttpDataSourceException -> cause.cause is IOException &&
            cause.cause !is javax.net.ssl.SSLPeerUnverifiedException
        is java.net.SocketException, is java.net.SocketTimeoutException, is java.net.UnknownHostException,
        is java.io.EOFException, is java.io.InterruptedIOException -> true
        else -> !graph.connectivity.online() && cause is IOException
    }

    private fun retrySource(message: String, transient: Boolean): Boolean {
        if (!transient || offline != null || activeMedia.isBlank() || command.optBoolean("paused")) return false
        if (sourceRecovery?.isActive == true) return true
        val online = graph.connectivity.online()
        val waitForCore = socket?.online?.takeIf { !it.value && retry >= 7 }
        if (online && retry >= 7 && waitForCore == null) return false
        val at = position()
        checkpoint()
        val epoch = generation
        mutable.value = mutable.value.copy(position = at, playing = false, buffering = true, error = message)
        sourceRecovery = scope.launch {
            if (!online) {
                graph.connectivity.changes().first { it.available }
                retry = 0
            } else if (waitForCore != null) {
                waitForCore.first { it }
                retry = 0
            }
            delay((750L shl retry.coerceAtMost(5)).coerceAtMost(20000L))
            if (epoch != generation) return@launch
            sourceRecovery = null
            if (command.optBoolean("paused")) {
                mutable.value = mutable.value.copy(buffering = false)
                return@launch
            }
            retry++
            val next = JSONObject(command.toString()).put("position", at)
            next.remove("url")
            start(next, false)
        }
        return true
    }

    private fun tick() {
        val p = player ?: return
        if (activeMedia.isNotBlank() && !readyToReport) return
        mutable.value =
            mutable.value.copy(
                position = position(),
                playing = p.isPlaying,
                buffering = p.playbackState == Player.STATE_BUFFERING || sourceRecovery?.isActive == true,
                output = graph.devices.snapshot(),
            )
        if (activeMedia.isNotBlank()) {
            if (offline != null) graph.history.sample(position(), p.isPlaying)
            if (p.playbackState != Player.STATE_ENDED)
                mutable.value.track?.let {
                    graph.recovery.record(
                        it,
                        position(),
                        command.text("zone_id"),
                        cacheKey.orEmpty(),
                        offline != null,
                    )
                }
        }
        if (activeMedia.isNotBlank() && p.playbackState != Player.STATE_ENDED)
            report(if (p.playWhenReady && p.playbackSuppressionReason == Player.PLAYBACK_SUPPRESSION_REASON_NONE)
                "playing" else "paused")
    }

    fun signalPath(current: Playing): JSONObject {
        val output = current.output
        val t = current.track
        val processing = mutableListOf<String>()
        livePlan?.let { p ->
            if (p.codec != WireCodec.ORIGINAL)
                processing.add(
                    if (p.codec == WireCodec.OPUS) "Core Opus有损编码 ${p.bitrate} kbps"
                    else "Core按输出上限转换 ${p.rate} Hz / ${p.bits} bit"
                )
        }
        if (output.isNull("mixer")) processing.add("Android共享输出；系统混音器实际格式未公开")
        return json(
                "output" to output.text("device"),
                "sample_rate" to output.optInt("rate"),
                "channels" to output.optInt("channels"),
                "bit_depth" to output.optInt("bits"),
                "sample_type" to
                    if (output.optInt("encoding") == android.media.AudioFormat.ENCODING_PCM_FLOAT)
                        "f32"
                    else "integer",
                "exclusive" to !output.isNull("mixer"),
                "mixer_sample_rate" to output.optJSONObject("mixer")?.optInt("rate"),
                "mixer_bit_depth" to output.optJSONObject("mixer")?.optInt("bits"),
                "bit_perfect_eligible" to
                    (!output.isNull("mixer") &&
                        t?.lossless == true &&
                        !t.dsd &&
                        t.rate == livePlan?.rate &&
                        t.bits == livePlan?.bits &&
                        t.channels == livePlan?.channels),
                "processing" to org.json.JSONArray(processing),
                "source" to json("format" to t?.format, "sample_rate" to t?.rate,
                    "bit_depth" to t?.bits, "channels" to t?.raw?.optInt("channels")),
                "transport_format" to livePlan?.takeIf { it.codec != WireCodec.ORIGINAL }?.let { plan ->
                    json("sample_rate" to plan.rate, "bit_depth" to plan.bits.takeUnless { plan.codec == WireCodec.OPUS })
                },
                "transport" to
                    (current.transport + if (current.cached) " · 本机缓存" else ""),
                "decoder" to current.decoder,
                "android_output" to output,
            )
    }

    private fun reportAfterReconnect() {
        if (ended == activeMedia) {
            report("ended", force = true)
        } else if (readyToReport || sourceRecovery?.isActive == true || command.optBoolean("paused")) {
            lastSignal = ""
            report(if (command.optBoolean("paused")) "paused" else "playing", force = true)
        }
    }

    private fun report(status: String, force: Boolean = false) {
        if (activeMedia.isBlank() || offline != null) return
        val connected = socket?.takeIf { it.online.value } ?: return
        val now = android.os.SystemClock.elapsedRealtime()
        if (!force && status != "ended" && now - lastReport < 900) return
        val current = mutable.value
        val signal = signalPath(current)
        val report =
            json(
                "type" to "state",
                "zone_id" to command.text("zone_id"),
                "endpoint_id" to graph.preferences.endpointId,
                "core_playback_id" to activeMedia,
                "track_id" to current.track?.id,
                "status" to status,
                "position" to position(),
            )
        val chain = signal.toString()
        val signature = "$status:${(position()*1000).toLong()}:$chain"
        if (!force && status != "playing" && signature == lastStateSignature) return
        if (chain != lastSignal) report.put("signal_path", signal)
        if (connected.send(report)) {
            lastReport = now
            lastStateSignature = signature
            lastSignal = chain
        }
    }

    private fun fail(
        message: String,
        sourceFailure: Boolean = false,
        deviceFailure: Boolean = false,
    ) {
        mutable.value = mutable.value.copy(error = message, playing = false, buffering = false)
        socket?.send(
            json(
                "type" to "error",
                "zone_id" to command.text("zone_id"),
                "endpoint_id" to graph.preferences.endpointId,
                "core_playback_id" to activeMedia,
                "track_id" to mutable.value.track?.id,
                "message" to message,
                "source_failed" to sourceFailure,
                "device_failed" to deviceFailure,
                "recoverable" to false,
            )
        )
        val at = position()
        checkpoint()
        if (offline != null) {
            graph.history.sample(at, false, force = true)
            graph.history.finish("interrupted")
        }
        stopPlayer(clearItem = false)
        currentCache = null
        mutable.value = mutable.value.copy(position = at)
    }

    private fun cancelPreparation() {
        ++generation
        preparing?.cancel()
        idleRelease?.cancel()
        sourceRecovery?.cancel()
        sourceRecovery = null
        PlaybackService.current.get()?.finishPreparation()
    }

    private fun stopPlayer(clearItem: Boolean = true, keepInstance: Boolean = false) {
        interruption.cancel()
        if (!keepInstance) activeMedia = ""
        readyToReport = false
        player?.stop()
        if (clearItem) player?.clearMediaItems()
        cacheKey?.let { graph.mediaCache.unprotect(it) }
        cacheKey = null
        graph.devices.clearMixer()
    }

    fun checkpoint() {
        if (activeMedia.isNotBlank())
            mutable.value.track?.let {
                graph.recovery.record(
                    it,
                    position(),
                    command.text("zone_id"),
                    cacheKey.orEmpty(),
                    offline != null,
                    true,
                )
                if (offline != null)
                    graph.history.sample(position(), player?.isPlaying == true, force = true)
            }
    }

    fun networkChanged(routeChanged: Boolean = false) {
        // Keep a healthy buffered source and its precision. Reconnect control separately; the
        // next play chooses Wi-Fi/mobile quality. Never replace mid-song just to change codec.
        socket?.reconnectIfNeeded(routeChanged)
        monitor?.reconnectIfNeeded(routeChanged)
        if (foreground) graph.history.requestSync()
    }

    fun releasePlayback() {
        ++generation
        preparing?.cancel()
        idleRelease?.cancel()
        sourceRecovery?.cancel()
        sourceRecovery = null
        stopPlayer()
        player?.release()
        player = null
        graph.devices.release()
    }

    fun disconnect() {
        sleepAfter(0)
        checkpoint()
        graph.history.finish("interrupted")
        ++generation
        preparing?.cancel()
        reporting?.cancel()
        socket?.close()
        socket = null
        closeMonitor()
        releasePlayback()
        api = null
        authorizedTransport = false
        requestedCache = null
        currentCache = null
        offline = null
        zoneState.value = emptyList()
        remoteTiming = CoreProgressTiming()
        endpointRefresh?.cancel()
        endpointState.value = emptyMap()
        labelRefresh?.cancel()
        labelState.value = emptyMap()
        selectionNamespace = null
        pendingSelection = null
        zonesLoaded = false
        endpointsLoaded = false
        selection.value = ""
        mutable.value = Playing()
    }
}

@UnstableApi
private class CompletedSource(
    private val delegate: DataSource,
    private val finished: (Long) -> Unit,
) : DataSource by delegate {
    private var bytes = 0L
    private var eof = false
    private var openEnded = false
    private var start = 0L

    override fun open(dataSpec: DataSpec): Long {
        bytes = 0
        eof = false
        openEnded = dataSpec.length == C.LENGTH_UNSET.toLong()
        start = dataSpec.position
        return delegate.open(dataSpec)
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
        delegate.read(buffer, offset, length).also {
            if (it == C.RESULT_END_OF_INPUT) eof = true else if (it > 0) bytes += it
        }

    override fun close() {
        delegate.close()
        if (bytes > 0) finished(if (eof && openEnded) start + bytes else 0)
    }
}
