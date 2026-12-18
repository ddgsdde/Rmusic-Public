@file:OptIn(androidx.media3.common.util.UnstableApi::class)

package com.rmusic.nativeapp.playback

import android.app.*
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import androidx.media3.common.*
import androidx.media3.common.util.BitmapLoader
import androidx.media3.datasource.DataSourceBitmapLoader
import androidx.media3.session.*
import coil3.request.ImageRequest
import coil3.request.SuccessResult
import coil3.request.allowHardware
import coil3.toBitmap
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.SettableFuture
import com.rmusic.core.json
import com.rmusic.nativeapp.MainActivity
import com.rmusic.nativeapp.RMusicApplication
import com.rmusic.nativeapp.artworkCacheKey
import java.lang.ref.WeakReference
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** The same foreground owner keeps Core control available and later acquires media playback. */
class PlaybackService : MediaSessionService() {
    companion object {
        private const val PREPARE = "rmusic.prepare-playback"
        private const val REMOTE = "rmusic.enable-remote"
        private const val CONTROL = "rmusic.control."
        private const val START_ERROR = "Android 暂时无法启动后台播放，请打开 R-Music 后继续"

        var current = WeakReference<PlaybackService>(null)
            private set
        private val admitted = MutableStateFlow<PlaybackService?>(null)

        fun requestRemoteControl(context: Context) {
            request(context, REMOTE)
        }

        suspend fun requirePlayback(context: Context, visible: Boolean): PlaybackService {
            current.get()?.let { service ->
                if (service.preparing || service.isPlaybackOngoing()) return service
                if (visible || service.graph.preferences.backgroundControl) {
                    service.beginPlaybackForeground()
                    return service
                }
            }
            check(visible) { START_ERROR }
            request(context, PREPARE)
            return withTimeoutOrNull(4_000) { admitted.filterNotNull().first() }
                ?: error(START_ERROR)
        }

        private fun request(context: Context, action: String) {
            try {
                context.startForegroundService(Intent(context, PlaybackService::class.java).setAction(action))
            } catch (error: IllegalStateException) {
                android.util.Log.w("RMusicPlayback", "Unable to start playback service", error)
                throw IllegalStateException(START_ERROR)
            }
        }
    }

    private var session: MediaSession? = null
    private var opening: PendingIntent? = null
    private var preparing = false
    internal val awaitingPlayback: Boolean get() = preparing
    private var startupDeadline: Job? = null
    private var artworkUri: Uri? = null
    private var artworkFuture: ListenableFuture<Bitmap>? = null
    private val graph
        get() = (application as RMusicApplication).graph

    override fun onCreate() {
        super.onCreate()
        current = WeakReference(this)
        setShowNotificationForIdlePlayer(SHOW_NOTIFICATION_FOR_IDLE_PLAYER_AFTER_STOP_OR_ERROR)
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(
                NotificationChannel("music", "音乐与远程控制", NotificationManager.IMPORTANCE_LOW)
            )
        opening =
            PendingIntent.getActivity(
                this,
                0,
                Intent(this, MainActivity::class.java),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        setMediaNotificationProvider(
            DefaultMediaNotificationProvider.Builder(this)
                .setNotificationId(71)
                .setChannelId("music")
                .build()
        )
        val engine = graph.runtime
        fun forwarded(player: Player): Player =
            object : ForwardingPlayer(player) {
                private fun send(
                    action: String,
                    body: org.json.JSONObject = org.json.JSONObject(),
                ) {
                    graph.scope.launch {
                        runCatching { engine.localControl(action, body, fromMediaSession = true) }
                            .onFailure { graph.report(it.message ?: "操作失败") }
                    }
                }

                override fun getCurrentPosition() = (engine.position() * 1000).toLong()

                override fun getContentPosition() = currentPosition

                override fun getDuration() = mediaMetadata.durationMs ?: super.getDuration()

                override fun getContentDuration() = duration

                override fun isCurrentMediaItemSeekable() =
                    super.isCurrentMediaItemSeekable() || currentMediaItem != null && duration > 0

                override fun isCurrentMediaItemLive() =
                    mediaMetadata.durationMs == null && super.isCurrentMediaItemLive()

                override fun getAvailableCommands() =
                    super.getAvailableCommands()
                        .buildUpon()
                        .addIf(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM, isCurrentMediaItemSeekable)
                        .add(Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM)
                        .add(Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM)
                        .build()

                override fun isCommandAvailable(command: Int) = availableCommands.contains(command)

                override fun setPlayWhenReady(playWhenReady: Boolean) {
                    if (playWhenReady) play() else pause()
                }

                override fun play() {
                    send("play")
                }

                override fun pause() {
                    send("pause")
                }

                override fun stop() {
                    send("stop")
                }

                override fun seekTo(positionMs: Long) {
                    send("seek", json("position" to positionMs / 1000.0))
                }

                override fun seekTo(mediaItemIndex: Int, positionMs: Long) {
                    if (mediaItemIndex == currentMediaItemIndex) seekTo(positionMs)
                }

                override fun seekToNextMediaItem() {
                    send("next")
                }

                override fun seekToPreviousMediaItem() {
                    send("previous")
                }
            }
        session =
            MediaSession.Builder(this, forwarded(engine.ensurePlayer()))
                .setSessionActivity(opening!!)
                .setBitmapLoader(object : BitmapLoader {
                    private val decoder = DataSourceBitmapLoader(this@PlaybackService)
                    override fun supportsMimeType(mimeType: String) = decoder.supportsMimeType(mimeType)
                    override fun decodeBitmap(data: ByteArray) = decoder.decodeBitmap(data)
                    override fun loadBitmap(uri: Uri) = loadArtwork(uri)
                })
                .build()
        addSession(checkNotNull(session))
        engine.onPlayerChanged = { session?.setPlayer(forwarded(it)) }
    }

    private fun beginPlaybackForeground() {
        try {
            showForeground(true)
        } catch (error: IllegalStateException) {
            android.util.Log.w("RMusicPlayback", "Unable to promote playback service", error)
            throw IllegalStateException(START_ERROR)
        }
        preparing = true
        startupDeadline?.cancel()
        startupDeadline = graph.scope.launch {
            delay(30_000)
            if (!graph.runtime.preparingSource) finishPreparation()
        }
        admitted.value = this
    }

    fun sourceSettled() {
        if (session?.player?.playWhenReady != true) finishPreparation()
    }

    fun finishPreparation() {
        if (!preparing) return
        preparing = false
        admitted.value = null
        startupDeadline?.cancel()
        startupDeadline = null
        graph.runtime.trimIdleTransport()
        val media = session ?: return
        if (media.player.currentMediaItem == null && !graph.preferences.backgroundControl) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        } else {
            onUpdateNotification(media, isPlaybackOngoing() ||
                media.player.playWhenReady && media.player.playbackState in Player.STATE_BUFFERING..Player.STATE_READY)
        }
    }

    private fun loadArtwork(uri: Uri): ListenableFuture<Bitmap> {
        if (uri == artworkUri) artworkFuture?.let { return it }
        val future = SettableFuture.create<Bitmap>()
        artworkUri = uri
        artworkFuture = future
        val namespace = graph.api.value?.session?.cacheNamespace
        val request = ImageRequest.Builder(this).data(uri.toString()).size(384).allowHardware(false).apply {
            if (namespace != null) diskCacheKey(artworkCacheKey(namespace, uri.toString()))
        }.build()
        val job = graph.scope.launch {
            try {
                val result = graph.images.execute(request) as? SuccessResult ?: error("封面无法读取")
                future.set(result.image.toBitmap())
                if (graph.preferences.backgroundControl && session?.player?.mediaMetadata?.artworkUri == uri) {
                    showForeground(graph.runtime.state.value.let { it.playing || it.buffering })
                }
            } catch (error: Exception) {
                future.setException(error)
            }
        }
        future.addListener({ if (future.isCancelled) job.cancel() }, Runnable::run)
        return future
    }

    private fun showForeground(media: Boolean) {
        val state = graph.runtime.state.value
        val builder =
            Notification.Builder(this, "music")
                .setSmallIcon(android.R.drawable.ic_media_play)
                .setContentIntent(opening)
                .setOnlyAlertOnce(true)
                .setContentTitle(state.track?.title ?: "R-Music · 已连接 Core")
                .setContentText(state.track?.artist ?: "允许其他设备控制此播放端")
                .setOngoing(media || graph.preferences.backgroundControl)
        session?.let { s ->
            s.player.mediaMetadata.artworkUri?.let { uri ->
                val artwork = loadArtwork(uri)
                if (artwork.isDone) runCatching { artwork.get() }.getOrNull()?.let(builder::setLargeIcon)
            }
            builder.setStyle(
                Notification.MediaStyle()
                    .setMediaSession(s.platformToken)
                    .setShowActionsInCompactView(0, 1, 2)
            )
            fun action(name: String, icon: Int, description: String) {
                val intent = Intent(this, PlaybackService::class.java).setAction("$CONTROL$name")
                val pending =
                    PendingIntent.getService(
                        this,
                        name.hashCode(),
                        intent,
                        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                    )
                builder.addAction(Notification.Action.Builder(icon, description, pending).build())
            }
            action("previous", android.R.drawable.ic_media_previous, "上一首")
            action(
                if (state.playing) "pause" else "play",
                if (state.playing) android.R.drawable.ic_media_pause
                else android.R.drawable.ic_media_play,
                if (state.playing) "暂停" else "播放",
            )
            action("next", android.R.drawable.ic_media_next, "下一首")
        }
        if (Build.VERSION.SDK_INT >= 29) {
            var type =
                if (media) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
                else ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
            if (graph.preferences.backgroundControl)
                type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
            startForeground(71, builder.build(), type)
        } else startForeground(71, builder.build())
    }

    override fun onUpdateNotification(session: MediaSession, startInForegroundRequired: Boolean) {
        if (preparing) {
            if (!startInForegroundRequired || session.player.currentMediaItem == null ||
                !session.player.playWhenReady) return
            preparing = false
            admitted.value = null
            startupDeadline?.cancel()
            startupDeadline = null
        }
        val transient = session.player.playWhenReady &&
            session.player.playbackSuppressionReason == Player.PLAYBACK_SUPPRESSION_REASON_TRANSIENT_AUDIO_FOCUS_LOSS
        if (graph.preferences.backgroundControl)
            showForeground(startInForegroundRequired || transient || graph.runtime.preparingSource)
        else super.onUpdateNotification(session, startInForegroundRequired || transient)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (val action = intent?.action) {
            PREPARE -> {
                try {
                    beginPlaybackForeground()
                } catch (error: IllegalStateException) {
                    graph.report(START_ERROR)
                    stopSelf(startId)
                }
                return START_NOT_STICKY
            }
            REMOTE -> {
                if (graph.preferences.backgroundControl) updateRemotePolicy()
                else stopSelf(startId)
                return START_NOT_STICKY
            }
            else -> if (action?.startsWith(CONTROL) == true) {
                graph.scope.launch {
                    runCatching { graph.runtime.localControl(action.removePrefix(CONTROL), fromMediaSession = true) }
                        .onFailure { graph.report(it.message ?: "操作失败") }
                }
                return START_NOT_STICKY
            }
        }
        return super.onStartCommand(intent, flags, startId)
    }

    fun updateRemotePolicy() {
        if (graph.preferences.backgroundControl) {
            showForeground(graph.runtime.state.value.let { it.playing || it.buffering })
        } else if (!preparing) {
            val media = session
            if (media == null || media.player.currentMediaItem == null) {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            } else {
                onUpdateNotification(media, isPlaybackOngoing())
            }
        }
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        if (!graph.preferences.backgroundControl && !preparing) super.onTaskRemoved(rootIntent)
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        if (current.get() === this) current.clear()
        if (admitted.value === this) admitted.value = null
        startupDeadline?.cancel()
        graph.runtime.onPlayerChanged = null
        artworkFuture?.cancel(true)
        session?.let {
            removeSession(it)
            it.release()
        }
        session = null
        val state = graph.runtime.state.value
        if (!state.playing && !state.buffering) graph.runtime.releasePlayback()
        super.onDestroy()
    }
}
