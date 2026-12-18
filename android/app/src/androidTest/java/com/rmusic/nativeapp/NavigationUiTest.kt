@file:OptIn(androidx.media3.common.util.UnstableApi::class)

package com.rmusic.nativeapp

import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import com.rmusic.core.*
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test

class NavigationUiTest {
    @get:Rule val ui = createAndroidComposeRule<MainActivity>()
    private val graph
        get() = (ui.activity.application as RMusicApplication).graph

    @Test
    fun librarySortSelectionArtistAlbumsMetadataAndDeviceSettings() {
        ui.waitUntil(15000) { graph.api.value != null }
        check(
            graph.api.value!!.session.address == "http://127.0.0.1:18874" &&
                graph.api.value!!.session.username == "android-qa"
        ) {
            "仅允许独立Android QA Core"
        }
        ui.onNodeWithText("曲库").performClick()
        ui.onNodeWithText("歌曲").performClick()
        ui.onNodeWithText("排序").performClick()
        ui.onNodeWithText("最新发行").performClick()
        ui.onNode(hasScrollToIndexAction()).performScrollToNode(hasText("Android QA 1"))
        ui.onNode(hasScrollToIndexAction()).performScrollToIndex(0)
        ui.onNodeWithText("多选").performClick()
        ui.onNodeWithText("全选已加载").performClick()
        val total = runBlocking { graph.api.value!!.request("library/tracks?limit=50").rows().size }
        ui.onNodeWithText("已选 $total").assertIsDisplayed()
        ui.onNodeWithContentDescription("结束多选").performClick()
        ui.onNodeWithText("艺人").performClick()
        ui.waitUntil(10000) {
            ui.onAllNodesWithText("R-Music Test").fetchSemanticsNodes().isNotEmpty()
        }
        ui.onAllNodesWithText("R-Music Test").onFirst().performClick()
        ui.onNode(hasScrollToIndexAction()).performScrollToNode(hasContentDescription("编辑资料"))
        ui.onNodeWithContentDescription("编辑资料").performScrollTo().performClick()
        val description = "Native Android metadata QA ${System.currentTimeMillis()}"
        ui.onNodeWithText("简介").performTextClearance()
        ui.onNodeWithText("简介").performTextInput(description)
        ui.onNodeWithText("保存修改").performScrollTo().performClick()
        ui.waitUntil(10000) { ui.onAllNodesWithText("保存修改").fetchSemanticsNodes().isEmpty() }
        ui.onNodeWithText("专辑").performClick()
        ui.waitUntil(10000) {
            runCatching {
                    ui.onNode(hasScrollToIndexAction())
                        .performScrollToNode(hasText("Native Journey"))
                    true
                }
                .getOrDefault(false)
        }
        val api = graph.api.value!!
        val artist = runBlocking {
            api.request("library/artists?limit=50").rows().first {
                it.text("name") == "R-Music Test"
            }
        }
        val profile = runBlocking {
            api.request("library/catalog/artist/${pathId(artist.text("id"))}/profile")
        }
        assertEquals(description, profile.child("profile").text("description"))
        ui.onNodeWithText("我的").performClick()
        ui.onNode(hasScrollToIndexAction()).performScrollToNode(hasText("本机输出与 USB DAC"))
        ui.onNodeWithText("本机输出与 USB DAC").performClick()
        ui.onNodeWithText("Android 输出").assertIsDisplayed()
        ui.activity.onBackPressedDispatcher.onBackPressed()
    }
}
