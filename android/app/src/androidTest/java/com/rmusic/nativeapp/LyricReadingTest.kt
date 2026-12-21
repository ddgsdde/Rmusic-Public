package com.rmusic.nativeapp

import androidx.activity.ComponentActivity
import androidx.compose.material3.Text
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import com.rmusic.core.LyricClock
import com.rmusic.core.LyricGap
import com.rmusic.core.LyricLine
import com.rmusic.nativeapp.ui.lyricLabel
import com.rmusic.nativeapp.ui.rememberLyricReading
import org.junit.Rule
import org.junit.Test

class LyricReadingTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()

    @Test fun upgradingSameTrackKeepsPositionWhenLineNumbersChange() {
        val lines = androidx.compose.runtime.mutableStateOf(listOf(LyricLine(0, "前奏"), LyricLine(58000, "当前句")))
        val clock = LyricClock()
        ui.setContent {
            val reading = rememberLyricReading(lines.value, 59.0, false, 0, clock, 0, true, null)
            lines.value.getOrNull(reading.active.intValue)?.let { Text(it.text) }
        }
        ui.onNodeWithText("当前句").assertIsDisplayed()
        ui.runOnIdle {
            lines.value = listOf(LyricLine(0, "前奏"), LyricLine(30000, "新增句"),
                LyricLine(58200, "当前句 · 新版"), LyricLine(60000, "下一句"))
        }
        ui.onNodeWithText("当前句 · 新版").assertIsDisplayed()
    }

    @Test fun pausedSeekAcrossInterludeAndOutro() {
        val position = mutableDoubleStateOf(58.0)
        val clock = LyricClock()
        val lines = listOf(
            LyricLine(57174, "甲乙丙"),
            LyricLine(58860, "", gap = LyricGap(144220, false)),
            LyricLine(144220, "丁"),
            LyricLine(191190, "", gap = LyricGap(251250, true)),
        )
        ui.setContent {
            val reading = rememberLyricReading(lines, position.doubleValue, false, 0, clock, 0, true, null)
            lines.getOrNull(reading.active.intValue)?.let { Text(lyricLabel(it, true, reading)) }
        }
        ui.onNodeWithText("甲乙丙").assertIsDisplayed()
        fun seek(to: Double, expected: String) {
            ui.runOnIdle { position.doubleValue = to }
            ui.onNodeWithText(expected).assertIsDisplayed()
        }
        seek(59.0, "下一句  1:26")
        seek(143.9, "下一句  0:01")
        seek(144.3, "丁")
        seek(201.5, "尾奏  0:50")
        seek(58.0, "甲乙丙")
    }
}
