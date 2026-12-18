package com.rmusic.nativeapp.playback

import android.media.AudioManager
import android.media.AudioPlaybackConfiguration
import android.os.Build
import android.os.Handler
import android.os.Looper
import kotlinx.coroutines.*

/**
 * Media3 owns transient focus, including the gain callback. A full loss has no gain
 * callback. Only consider a short, observed interruption ending, never poll for focus.
 */
internal class InterruptionMonitor(
    private val audio: AudioManager,
    private val scope: CoroutineScope,
    private val bluetoothReady: () -> Boolean,
    private val resume: () -> Unit,
) {
    private val handler = Handler(Looper.getMainLooper())
    private var detach: (() -> Unit)? = null
    private var timeout: Job? = null
    private var settle: Job? = null
    private var requireBluetooth = false
    private var heardOther = false
    private var sawCall = false
    val pending get() = detach != null

    fun begin(voiceRoute: Boolean) {
        cancel()
        requireBluetooth = voiceRoute
        sawCall = voiceRoute || audio.mode != AudioManager.MODE_NORMAL
        heardOther = false
        val callback = object : AudioManager.AudioPlaybackCallback() {
            override fun onPlaybackConfigChanged(configs: MutableList<AudioPlaybackConfiguration>) {
                if (pending) changed()
            }
        }
        audio.registerAudioPlaybackCallback(callback, handler)
        val removeMode = if (Build.VERSION.SDK_INT >= 31) {
            val listener = AudioManager.OnModeChangedListener { changed() }
            audio.addOnModeChangedListener({ handler.post(it) }, listener)
            val remove: () -> Unit = { audio.removeOnModeChangedListener(listener) }
            remove
        } else null
        detach = {
            audio.unregisterAudioPlaybackCallback(callback)
            removeMode?.invoke()
        }
        timeout = scope.launch { delay(300_000); this@InterruptionMonitor.cancel() }
        changed()
    }

    fun changed() {
        if (!pending) return
        settle?.cancel()
        if (audio.mode != AudioManager.MODE_NORMAL) { sawCall = true; return }
        // Route callbacks can precede AudioFlinger becoming idle. Sample *after*
        // it has settled, including on the last callback when playback ends.
        settle = scope.launch {
            delay(450)
            if (audio.mode != AudioManager.MODE_NORMAL) { sawCall = true; return@launch }
            if (audio.isMusicActive && audio.activePlaybackConfigurations.isNotEmpty()) {
                heardOther = true
                return@launch
            }
            if (!sawCall && !heardOther) return@launch
            delay(300)
            if (pending && audio.mode == AudioManager.MODE_NORMAL && !audio.isMusicActive &&
                (!requireBluetooth || bluetoothReady())) {
                this@InterruptionMonitor.cancel()
                resume()
            }
        }
    }

    fun cancel() {
        val remove = detach
        detach = null
        remove?.invoke()
        timeout?.cancel()
        settle?.cancel()
        timeout = null
        settle = null
    }
}
