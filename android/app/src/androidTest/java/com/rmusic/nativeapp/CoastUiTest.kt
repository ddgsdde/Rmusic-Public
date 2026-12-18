@file:OptIn(androidx.media3.common.util.UnstableApi::class, androidx.compose.ui.test.ExperimentalTestApi::class)
package com.rmusic.nativeapp

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import com.rmusic.core.*
import kotlinx.coroutines.*
import org.junit.Rule
import org.junit.Test

/** Uses the signed-in test account set up by CoastPlaybackTest on the isolated emulator. */
class CoastUiTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()

    @Test fun homePlayerAndLyrics() {
        val args = InstrumentationRegistry.getArguments()
        org.junit.Assume.assumeTrue(args.containsKey("coastFixture"))
        val graph = (ui.activity.application as RMusicApplication).graph
        val runtime = graph.runtime
        ui.waitUntil(20000) { graph.api.value != null && runtime.selectedZone.value.isNotBlank() }
        val api = requireNotNull(graph.api.value)
        check(api.session.address == "http://10.0.2.2:18874" && api.session.username == "android-qa")
        val tracks = runBlocking { api.request("library/tracks?limit=10").rows().map(::Track).filter { it.title.startsWith("Coast QA ") } }
        runBlocking { withContext(Dispatchers.Main) { runtime.play(tracks) } }
        ui.waitUntil(20000) { runtime.state.value.playing }
        fun shot(name: String) {
            val i = InstrumentationRegistry.getInstrumentation()
            ui.waitForIdle()
            Thread.sleep(800)
            val bitmap = i.uiAutomation.takeScreenshot()
            i.targetContext.openFileOutput("coast-$name.png", 0).use {
                bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it)
            }
            bitmap.recycle()
        }
        ui.onNodeWithText("曲库").assertIsDisplayed()
        shot("home")
        ui.onNodeWithTag("coast-mini").performTouchInput { click(centerLeft + androidx.compose.ui.geometry.Offset(110f,0f)) }
        ui.waitUntil(7000) { ui.onAllNodesWithTag("coast-cover").fetchSemanticsNodes().isNotEmpty() }
        shot("player")
        ui.onNodeWithTag("coast-signal").performClick()
        shot("path")
        InstrumentationRegistry.getInstrumentation().sendKeyDownUpSync(android.view.KeyEvent.KEYCODE_BACK)
        ui.onNodeWithTag("coast-cover").performTouchInput { click() }
        shot("lyrics")
        ui.onNodeWithText("封面").performClick()
        ui.waitForIdle()
        val previous = runtime.state.value.track?.id
        ui.onNodeWithTag("coast-cover").performTouchInput { swipeLeft() }
        ui.waitUntil(15000) { runtime.state.value.track?.id != previous && runtime.state.value.playing }
        ui.onNodeWithTag("coast-cover").performTouchInput { swipeDown() }
        ui.waitUntil(5000) { ui.onAllNodesWithTag("coast-cover").fetchSemanticsNodes().isEmpty() }
        ui.onNodeWithText("曲库").assertIsDisplayed()
        ui.onNodeWithText("曲库").performClick()
        ui.onNodeWithText("歌曲").performClick()
        ui.onNodeWithText("多选").performClick()
        ui.waitUntil(5000) { ui.onAllNodes(isToggleable()).fetchSemanticsNodes().size >= 3 }
        val boxes = ui.onAllNodes(isToggleable())
        boxes[2].performClick()
        boxes[1].performClick()
        ui.onNodeWithText("更多").performClick()
        ui.onNodeWithText("添加到歌单").assertIsDisplayed()
        ui.onNodeWithText("加入播放队列").assertIsDisplayed()
        val zone = pathId(runtime.selectedZone.value)
        fun queue() = runBlocking { api.request("zones/$zone/queue?limit=50").rows().map { it.text("id") } }
        val before = queue()
        val rows = runBlocking { api.request("library/tracks?sort=default&storage=owned&listening=&limit=50&offset=0").rows() }
        val expected = rows.drop(1).take(2).map { it.text("id") }
        ui.onNodeWithText("下一首播放").performClick()
        ui.waitUntil(8000) { ui.onAllNodesWithText("播放所选").fetchSemanticsNodes().isEmpty() }
        val after = queue()
        val index = before.indexOf(runtime.state.value.track?.id)
        check(index >= 0 && after == before.take(index+1) + expected + before.drop(index+1))
        ui.onNodeWithText("多选").performClick()
        boxes[2].performClick()
        boxes[1].performClick()
        ui.onNodeWithText("播放所选").performClick()
        ui.waitUntil(8000) { ui.onAllNodesWithText("播放所选").fetchSemanticsNodes().isEmpty() }
        check(queue() == expected)
        ui.onNodeWithText("首页").performClick()
        val theme = graph.preferences.theme
        try {
            graph.preferences.theme = "dark"
            ui.activityRule.scenario.recreate()
            ui.waitUntil(15000) { ui.onAllNodesWithTag("coast-mini").fetchSemanticsNodes().isNotEmpty() }
            shot("dark-home")
            ui.onNodeWithTag("coast-mini").performTouchInput { click(centerLeft + androidx.compose.ui.geometry.Offset(110f, 0f)) }
            ui.waitUntil(6000) { ui.onAllNodesWithTag("coast-cover").fetchSemanticsNodes().isNotEmpty() }
            shot("dark-player")
        } finally { graph.preferences.theme = theme }
        runBlocking { withContext(Dispatchers.Main) { runtime.localControl("stop") } }
    }
}
