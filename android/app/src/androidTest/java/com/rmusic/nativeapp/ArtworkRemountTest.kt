package com.rmusic.nativeapp

import android.graphics.Bitmap
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.dp
import coil3.ImageLoader
import coil3.request.ImageRequest
import coil3.request.SuccessResult
import com.rmusic.nativeapp.ui.ArtworkThumbnail
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test

class ArtworkRemountTest {
    @get:Rule val ui = createAndroidComposeRule<ComponentActivity>()

    @Test fun warmThumbnailIsOpaqueImmediatelyAfterRemount() {
        val loader = ImageLoader.Builder(ui.activity).build()
        val bitmap = Bitmap.createBitmap(256, 256, Bitmap.Config.ARGB_8888).apply {
            eraseColor(android.graphics.Color.GREEN)
        }
        val request = ImageRequest.Builder(ui.activity).data(bitmap).memoryCacheKey("cover").size(256).build()
        try {
            runBlocking { check(loader.execute(request) is SuccessResult) }
            val page = mutableIntStateOf(0)
            ui.setContent {
                key(page.intValue) {
                    Box(Modifier.size(48.dp).testTag("artwork")) {
                        ArtworkThumbnail(request, loader, reduced = false)
                    }
                }
            }
            ui.waitForIdle()
            ui.mainClock.autoAdvance = false
            ui.runOnIdle { page.intValue++ }
            ui.mainClock.advanceTimeBy(80)
            val pixels = ui.onNodeWithTag("artwork").captureToImage().toPixelMap()
            val center = pixels[pixels.width / 2, pixels.height / 2]
            check(center.green > .95f && center.red < .05f && center.alpha > .95f) { "Cached cover: $center" }
        } finally {
            ui.mainClock.autoAdvance = true
            loader.shutdown()
        }
    }
}
