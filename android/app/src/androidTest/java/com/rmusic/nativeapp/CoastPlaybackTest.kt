@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp

import android.app.Notification
import android.app.NotificationManager
import android.media.session.MediaController
import android.media.session.MediaSession
import android.media.session.PlaybackState
import androidx.lifecycle.Lifecycle
import android.media.AudioFocusRequest
import android.media.AudioManager
import androidx.media3.common.Player
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.rmusic.core.*
import com.rmusic.nativeapp.playback.PlaybackService
import kotlinx.coroutines.*
import org.junit.Test

/** Only for an isolated emulator with the dedicated, silent loopback fixture. */
class CoastPlaybackTest {
    @Test fun interruption() = runBlocking {
        val args = InstrumentationRegistry.getArguments()
        org.junit.Assume.assumeTrue(args.containsKey("coastFixture"))
        val root = requireNotNull(args.getString("coastFixture"))
        val url = "http://10.0.2.2:18874"
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val graph = (context.applicationContext as RMusicApplication).graph
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        fun systemCard(): MediaController {
            val card = context.getSystemService(NotificationManager::class.java)
                .activeNotifications.first { it.id == 71 }.notification
            @Suppress("DEPRECATION")
            val token = requireNotNull(card.extras.getParcelable<MediaSession.Token>(Notification.EXTRA_MEDIA_SESSION))
            return MediaController(context, token)
        }
        val runtime = graph.runtime
        val audio = context.getSystemService(AudioManager::class.java)
        fun request(gain: Int) = AudioFocusRequest.Builder(gain)
            .setOnAudioFocusChangeListener { }.build()
        suspend fun awaitState(label: String, expected: () -> Boolean) {
            check(withTimeoutOrNull(20000) { while (!expected()) delay(100); true } == true) {
                "$label failed: " + runtime.state.value.error
            }
            android.util.Log.i("CoastPlayback", label)
        }
        withContext(Dispatchers.Main) {
            val qa = "android-qa"
            val password = requireNotNull(args.getString("coastPassword"))
            delay(700)
            if (graph.api.value == null) {
                if (!CoreApi.inspect(url).optBoolean("initialized")) {
                    graph.initialize(url, qa, password, requireNotNull(args.getString("coastBootstrap")))
                } else graph.login(url, qa, password)
            }
            val api = requireNotNull(graph.api.value)
            check(api.session.address == url && api.session.username == qa)
            if (api.request("library/tracks?limit=10").rows().isEmpty()) {
                api.request("library/roots", "POST", json("path" to root))
                api.request("library/scan", "POST", json())
                delay(2500)
            }
            val tracks = api.request("library/tracks?limit=10").rows().map(::Track)
                .filter { it.title.startsWith("Coast QA ") }
            check(tracks.isNotEmpty())
            awaitState("zone") { runtime.zones.value.any { it.text("endpoint_id") == graph.preferences.endpointId } }
            runtime.selectZone(runtime.zones.value.first { it.text("endpoint_id") == graph.preferences.endpointId }.text("id"))
            runtime.play(tracks)
            awaitState("playing") { runtime.state.value.playing && runtime.position() > 0.5 }
            val transient = request(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            withContext(Dispatchers.IO) { scenario.moveToState(Lifecycle.State.CREATED) }
            check(!runtime.foreground)
            delay(3500) // Exclude the activity transition and initial artwork decode.
            val startCpu = android.os.Process.getElapsedCpuTime()
            val initialUnderruns = graph.devices.snapshot().getInt("underruns")
            val startPosition = runtime.position()
            delay(6000)
            check(runtime.position() - startPosition > 4)
            check(graph.devices.snapshot().getInt("underruns") == initialUnderruns) { "background audio underrun" }
            android.util.Log.i("CoastPlayback", "Background CPU ms over 6s: " +
                (android.os.Process.getElapsedCpuTime() - startCpu))
            withContext(Dispatchers.IO) { scenario.moveToState(Lifecycle.State.RESUMED) }
            try {
                check(audio.requestAudioFocus(transient) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
                awaitState("transient pause") { !runtime.state.value.playing }
            } finally { audio.abandonAudioFocusRequest(transient) }
            awaitState("automatic resume") { runtime.state.value.playing }
            val permanent = request(AudioManager.AUDIOFOCUS_GAIN)
            try {
                check(audio.requestAudioFocus(permanent) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
                awaitState("permanent pause") { !runtime.state.value.playing }
                val at = runtime.position()
                withContext(Dispatchers.IO) { scenario.moveToState(Lifecycle.State.CREATED) }
                val idleStart = android.os.Process.getElapsedCpuTime()
                delay(32_000)
                android.util.Log.i("CoastPlayback", "Paused CPU ms over 32s: " + (android.os.Process.getElapsedCpuTime() - idleStart))
                val card = systemCard()
                check(card.playbackState?.state == PlaybackState.STATE_PAUSED)
                check(card.metadata?.getString(android.media.MediaMetadata.METADATA_KEY_TITLE) == tracks.first().title)
                check(PlaybackService.current.get() != null && runtime.player?.currentMediaItem != null)
                check(runtime.player?.playbackState == Player.STATE_READY) { "lost paused session after 30s" }
                check(!runtime.state.value.playing && runtime.position() >= at - 0.2)
            } finally { audio.abandonAudioFocusRequest(permanent) }
            systemCard().transportControls.play()
            awaitState("system resume") { runtime.state.value.playing }
            withContext(Dispatchers.IO) { scenario.moveToState(Lifecycle.State.RESUMED) }
            val other = android.media.AudioTrack.Builder()
                .setAudioAttributes(android.media.AudioAttributes.Builder()
                    .setUsage(android.media.AudioAttributes.USAGE_MEDIA).build())
                .setAudioFormat(android.media.AudioFormat.Builder().setSampleRate(44100)
                    .setChannelMask(android.media.AudioFormat.CHANNEL_OUT_STEREO)
                    .setEncoding(android.media.AudioFormat.ENCODING_PCM_16BIT).build())
                .setTransferMode(android.media.AudioTrack.MODE_STATIC)
                .setBufferSizeInBytes(44100 * 4 * 4).build()
            try {
                check(audio.requestAudioFocus(permanent) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
                awaitState("competing audio pause") { !runtime.state.value.playing }
                val silence = ByteArray(44100 * 4 * 4)
                check(other.write(silence, 0, silence.size) == silence.size)
                other.play()
                withContext(Dispatchers.IO) { scenario.moveToState(Lifecycle.State.CREATED) }
                check(!runtime.foreground)
                delay(2000)
                check(audio.isMusicActive) { "test AudioTrack is inactive" }
                check(!runtime.state.value.playing)
            } finally {
                other.release()
                audio.abandonAudioFocusRequest(permanent)
            }
            awaitState("other media ended") { runtime.state.value.playing }
            check(!runtime.foreground)
            withContext(Dispatchers.IO) { scenario.moveToState(Lifecycle.State.RESUMED) }
            try {
                check(audio.requestAudioFocus(transient) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
                awaitState("second interruption") { !runtime.state.value.playing }
                runtime.localControl("pause", fromMediaSession = true)
                awaitState("explicit pause") { runtime.player?.playWhenReady == false }
            } finally { audio.abandonAudioFocusRequest(transient) }
            delay(1200)
            check(!runtime.state.value.playing)
            runtime.localControl("stop")
        }
        scenario.close()
    }
}
