package com.rmusic.nativeapp

import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.test.core.app.ActivityScenario
import com.rmusic.nativeapp.ui.MobileIcon
import com.rmusic.nativeapp.ui.MobileIcons
import com.rmusic.nativeapp.ui.MobileTheme
import com.rmusic.nativeapp.ui.PlayerLayout
import com.rmusic.nativeapp.ui.PlayerShortcuts
import com.rmusic.nativeapp.ui.PlayerTransport
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PlayerLayoutTest {
    private data class Viewport(val width: Int, val height: Int, val dpi: Int, val font: Float = 1f, val wide: Boolean = false)

    @Test
    fun transportStaysCenteredAndShortcutsStayReachableAcrossPhoneSizes() {
        val viewports = listOf(
            Viewport(320, 568, 160),
            Viewport(360, 744, 640),
            Viewport(412, 860, 440, 1.3f),
            Viewport(744, 352, 240, wide = true),
            Viewport(248, 460, 320, 1.5f),
        )
        var current by mutableStateOf(viewports.first())
        var showFooter by mutableStateOf(false)
        val measured = mutableMapOf<String, Rect>()
        fun bounds(name: String) = Modifier.onGloballyPositioned {
            measured[name] = Rect(it.positionInRoot(), Size(it.size.width.toFloat(), it.size.height.toFloat()))
        }
        ActivityScenario.launch(ComponentActivity::class.java).use { scenario ->
            scenario.onActivity { activity ->
                activity.setContent {
                    val viewport = current
                    key(viewport) {
                        CompositionLocalProvider(LocalDensity provides Density(viewport.dpi / 160f, viewport.font)) {
                            MobileTheme("dark", reducedMotion = true) {
                                val scroll = rememberScrollState()
                                LaunchedEffect(showFooter, scroll.maxValue) {
                                    if (showFooter && scroll.maxValue < Int.MAX_VALUE) scroll.scrollTo(scroll.maxValue)
                                }
                                val previewHeight = with(LocalDensity.current) { 20.sp.toDp() } * 3
                                Box(Modifier.size(viewport.width.dp, viewport.height.dp).then(bounds("viewport"))) {
                                    PlayerLayout(
                                        viewport.height.dp, viewport.wide, previewHeight, 8.dp,
                                        Modifier.fillMaxSize().verticalScroll(scroll).padding(horizontal = 12.dp),
                                        header = { Box(Modifier.fillMaxWidth().height(50.dp).then(bounds("header"))) },
                                        stage = { Box(Modifier.fillMaxSize().then(bounds("artwork"))) },
                                        controls = {
                                            Column(Modifier.fillMaxWidth().then(bounds("controls")),
                                                verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                                Text("曲名与艺人", Modifier.heightIn(min = 48.dp))
                                                Box(Modifier.fillMaxWidth().height(50.dp))
                                                PlayerTransport(MobileIcons.Play, "播放", true, {}, {}, {}, bounds("play"))
                                                PlayerShortcuts(modes = {
                                                    MobileIcon(MobileIcons.Shuffle, "随机播放", bounds("shuffle"), size = 48, iconSize = 15) {}
                                                    MobileIcon(MobileIcons.Repeat, "循环", bounds("repeat"), size = 48, iconSize = 15) {}
                                                }, tools = {
                                                    repeat(3) { index ->
                                                        MobileIcon(MobileIcons.More, "工具 $index", bounds("tool $index"), size = 48) {}
                                                    }
                                                })
                                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                                    Text("本机设备 · USB 音频输出", Modifier.weight(1f).heightIn(min = 48.dp))
                                                    MobileIcon(MobileIcons.Queue, "播放队列", bounds("queue"), size = 48) {}
                                                }
                                            }
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
            }
            fun readBounds(ready: (Map<String, Rect>) -> Boolean): Map<String, Rect> {
                val deadline = SystemClock.elapsedRealtime() + 5000
                while (SystemClock.elapsedRealtime() < deadline) {
                    var snapshot = emptyMap<String, Rect>()
                    scenario.onActivity { snapshot = measured.toMap() }
                    if (snapshot.keys.containsAll(listOf("viewport", "header", "artwork", "controls",
                            "play", "shuffle", "repeat", "tool 0", "queue")) && ready(snapshot)) return snapshot
                    SystemClock.sleep(32)
                }
                error("Layout never reached the expected bounds for $current")
            }

            for ((index, viewport) in viewports.withIndex()) {
                scenario.onActivity {
                    if (index != 0) measured.clear()
                    current = viewport
                    showFooter = false
                }
                val layout = readBounds { true }
                val artwork = layout.getValue("artwork")
                val header = layout.getValue("header")
                val play = layout.getValue("play")
                val controls = layout.getValue("controls")
                val available = layout.getValue("viewport")
                assertEquals("$viewport artwork starts just below the header", 4f * viewport.dpi / 160f,
                    artwork.top - header.bottom, 1f)
                assertEquals("$viewport horizontal center", if (viewport.wide) controls.center.x else available.center.x,
                    play.center.x, 1f)
                assertEquals("$viewport primary control diameter", 58f * viewport.dpi / 160f, play.width, 1f)

                val shuffle = layout.getValue("shuffle")
                val repeat = layout.getValue("repeat")
                val tools = layout.getValue("tool 0")
                assertEquals("$viewport mode buttons start at the leading edge", controls.left, shuffle.left, 1f)
                assertTrue("$viewport modes do not overlap", shuffle.right <= repeat.left)
                assertTrue("$viewport tools clear the mode buttons", repeat.right <= tools.left || repeat.bottom <= tools.top)
                scenario.onActivity { showFooter = true }
                readBounds { it.getValue("queue").bottom <= it.getValue("viewport").bottom + 1f }
            }
        }
    }
}
