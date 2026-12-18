package com.rmusic.nativeapp

import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import com.rmusic.core.CoreApi
import com.rmusic.core.CoreSession
import com.rmusic.core.SessionVault
import com.rmusic.core.Track
import com.rmusic.core.rows
import com.rmusic.core.text
import com.rmusic.nativeapp.playback.PlaybackService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Test

/** Runs on a real phone with a silent, independent Core and an independent audio-focus owner. */
class BackgroundAudioAcceptanceTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    @Test
    fun installFixtureSession() = runBlocking {
        val token = requireNotNull(InstrumentationRegistry.getArguments().getString("fixtureToken"))
        val address = "http://127.0.0.1:18876"
        val status = CoreApi.inspect(address)
        val session = CoreSession(address, token, status.text("core_id"), "", "", false)
        val api = CoreApi(session)
        try {
            val user = api.request("auth/me")
            check(user.text("username") == "metadata-qa")
            SessionVault(instrumentation.targetContext).save(session.copy(
                userId = user.text("id"), username = "metadata-qa", admin = true
            ))
        } finally { api.close() }
    }

    @Test
    fun backgroundStartFocusAndSystemResume() = runBlocking {
        val graph = (instrumentation.targetContext.applicationContext as RMusicApplication).graph
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        val oldMix = graph.preferences.mixWithOtherApps
        val oldRemote = graph.preferences.backgroundControl
        var fixtureAttached = false
        try {
            val api = withTimeout(15_000) {
                while (graph.api.value == null) delay(100)
                requireNotNull(graph.api.value)
            }
            check(api.session.username == "metadata-qa" && api.session.address == "http://127.0.0.1:18876")
            fixtureAttached = true
            val tracks = api.request("library/tracks?limit=30").rows().map(::Track)
                .filter { it.title.startsWith("Focus silent ") }.sortedBy { it.title }
            check(tracks.size == 2)
            await("local zone") { graph.runtime.zones.value.any { it.text("endpoint_id") == graph.preferences.endpointId } }
            val zone = graph.runtime.zones.value.first { it.text("endpoint_id") == graph.preferences.endpointId }.text("id")
            withContext(Dispatchers.Main) {
                graph.runtime.setBackgroundControl(false)
                graph.runtime.mixWithOtherApps(false)
                graph.runtime.selectZone(zone)
                PlaybackService.requirePlayback(graph.application, visible = graph.runtime.foreground)
            }
            // Deliver the Core's playback command only after the activity has gone into background.
            scenario.moveToState(Lifecycle.State.CREATED)
            check(!graph.runtime.foreground)
            delay(700)
            api.queue(zone, tracks, 0)
            await("delayed start in background") { graph.runtime.state.value.playing && graph.runtime.state.value.position > 1 }
            await("background auto next", 25_000) { graph.runtime.state.value.playing && graph.runtime.state.value.track?.id == tracks[1].id }
            scenario.moveToState(Lifecycle.State.RESUMED)
            await("foreground") { graph.runtime.foreground }
            signalHost("request transient focus")
            await("transient audio focus pause") { !graph.runtime.state.value.playing }
            signalHost("release transient focus")
            await("transient focus resumes") { graph.runtime.state.value.playing }
            scenario.moveToState(Lifecycle.State.RESUMED)
            signalHost("request permanent focus")
            await("loss of audio focus") { !graph.runtime.state.value.playing }
            val pausedAt = graph.runtime.state.value.position
            delay(32_000)
            withContext(Dispatchers.Main) {
                check(PlaybackService.current.get() != null)
                check(graph.runtime.player?.currentMediaItem?.mediaMetadata?.title == tracks[1].title)
                check(graph.runtime.state.value.position >= pausedAt)
            }
            signalHost("verify paused media session and resume")
            await("system play restores paused position") {
                graph.runtime.state.value.playing && graph.runtime.state.value.position >= pausedAt
            }

            scenario.moveToState(Lifecycle.State.RESUMED)
            withContext(Dispatchers.Main) { graph.runtime.mixWithOtherApps(true) }
            val beforeMix = graph.runtime.state.value.position
            signalHost("request competing playback")
            await("mixed playback advances") {
                graph.runtime.state.value.playing && graph.runtime.state.value.position > beforeMix + 2
            }
            signalHost("pause from the system media control")
            await("manual pause still works") { !graph.runtime.state.value.playing }
            signalHost("release competing playback")
            delay(2500)
            check(!graph.runtime.state.value.playing)
        } finally {
            if (fixtureAttached) withContext(Dispatchers.Main) {
                runCatching { graph.runtime.localControl("stop") }
                graph.runtime.mixWithOtherApps(oldMix)
                graph.runtime.setBackgroundControl(oldRemote)
            }
            scenario.close()
        }
    }

    private suspend fun await(label: String, timeout: Long = 12_000, condition: () -> Boolean) {
        try {
            withTimeout(timeout) { while (!condition()) delay(100) }
            android.util.Log.i("RMusicFocusTest", "Passed: $label")
        } catch (error: kotlinx.coroutines.TimeoutCancellationException) {
            val graph = (instrumentation.targetContext.applicationContext as RMusicApplication).graph
            throw AssertionError("$label: ${graph.runtime.state.value}", error)
        }
    }

    private fun signalHost(action: String) {
        android.util.Log.i("RMusicFocusTest", "Action: $action")
    }
}
