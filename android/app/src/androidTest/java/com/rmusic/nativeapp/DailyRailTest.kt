@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import com.rmusic.nativeapp.ui.*
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Rule
import org.junit.Test

class DailyRailTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()

    @Test fun rotateAndOpenSongActions() {
        val graph = (ui.activity.application as RMusicApplication).graph
        val actions = Actions(graph, Navigation())
        val page = PageData().apply {
            busy = false
            value = JSONObject().put("items", JSONArray((1..7).map {
                JSONObject().put("id", "qa-$it").put("title", "曲目$it").put("artist", "艺人$it")
            }))
        }
        ui.setContent { MobileTheme("light", false) { DailyRail(graph, actions, page) } }
        ui.onNodeWithText("曲目1").assertIsDisplayed()
        ui.onNodeWithText("曲目1").performTouchInput { swipeLeft() }
        ui.onNodeWithText("曲目2").assertIsDisplayed()
        ui.onNodeWithText("换一批").performClick()
        ui.onNodeWithText("曲目4").assertIsDisplayed()
        ui.onNodeWithText("曲目4").performTouchInput { longClick() }
        ui.onNodeWithText("下一首播放").assertIsDisplayed()
    }
}
