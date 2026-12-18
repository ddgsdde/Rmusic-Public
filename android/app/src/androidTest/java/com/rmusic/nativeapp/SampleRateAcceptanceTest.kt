package com.rmusic.nativeapp

import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.rmusic.core.Track
import com.rmusic.core.rows
import com.rmusic.media.OutputMode
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class SampleRateAcceptanceTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()

    @Test
    fun switchesBetween44100And48000() = runBlocking {
        val args = InstrumentationRegistry.getArguments()
        val address = requireNotNull(args.getString("clock_qa_address"))
        require(java.net.URI(address).host == "127.0.0.1")
        val graph = (ui.activity.application as RMusicApplication).graph
        val old = graph.preferences.policy.value
        withContext(Dispatchers.Main) {
            graph.login(address, "clock-qa", requireNotNull(args.getString("clock_qa_password")))
        }
        ui.waitUntil(20000) { graph.api.value != null && graph.runtime.selectedZone.value.isNotBlank() }
        val api = checkNotNull(graph.api.value)
        assertEquals(address, api.session.address)
        val tracks = api.request("library/tracks?limit=10").rows().map(::Track).associateBy { it.rate }
        try {
            withContext(Dispatchers.Main) {
                graph.preferences.save(old.copy(outputMode = OutputMode.AUTO, deviceId = 0, mobileOpus = false))
            }
            for (rate in listOf(44100, 48000, 44100, 48000)) {
                val track = tracks.getValue(rate)
                withContext(Dispatchers.Main) { graph.runtime.play(listOf(track)) }
                ui.waitUntil(15000) {
                    val state = graph.runtime.state.value
                    state.track?.id == track.id && state.playing && state.position > .2 &&
                        state.output.optInt("rate") == rate
                }
                assertEquals(rate, graph.devices.snapshot().optInt("rate"))
            }
        } finally {
            withContext(Dispatchers.Main) {
                graph.runtime.control("pause")
                graph.preferences.save(old)
            }
        }
    }
}
