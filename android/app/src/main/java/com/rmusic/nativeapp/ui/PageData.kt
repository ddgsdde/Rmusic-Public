@file:OptIn(
    androidx.media3.common.util.UnstableApi::class,
    androidx.compose.material3.ExperimentalMaterial3Api::class,
    androidx.compose.foundation.ExperimentalFoundationApi::class,
)

package com.rmusic.nativeapp.ui

import androidx.compose.foundation.*
import androidx.compose.animation.core.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.currentStateAsState
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.automirrored.rounded.*
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.unit.*
import com.rmusic.core.*
import com.rmusic.nativeapp.*
import kotlinx.coroutines.*
import org.json.JSONObject

class PageData {
    var value by mutableStateOf(JSONObject())
    var busy by mutableStateOf(true)
    var error by mutableStateOf("")
    var revision by mutableIntStateOf(0)
    var loadedRevision = -1
    var loadedCoreRevision = -1L

    fun reload() {
        revision++
    }
}

@Composable
fun rememberPage(
    graph: AppGraph, path: String, revalidate: String? = null, localFirst: String? = null, cachePath: String = path,
): PageData {
    val state = remember(path, cachePath) { PageData() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val coreRevision = when (path.substringBefore('?')) {
        "favorites", "playlists", "playlist-directory" -> graph.runtime.collectionRevision.collectAsStateWithLifecycle().value
        "device-groups" -> graph.runtime.groupRevision.collectAsStateWithLifecycle().value
        else -> 0L
    }
    LaunchedEffect(path, cachePath, revalidate, localFirst, state.revision, coreRevision, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            val revision = state.revision
            if (state.loadedRevision == revision && state.loadedCoreRevision == coreRevision) return@repeatOnLifecycle
            state.busy = true
            try {
                if (state.value.length() == 0) graph.repository.cached(cachePath)?.let { state.value = it }
                if (localFirst != null && state.value.length() == 0) {
                    try {
                        state.value = graph.repository.refresh(localFirst)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (_: Exception) {}
                }
                val first = graph.repository.refresh(path, cachePath)
                state.value = first
                if (revalidate != null && (first.optBoolean("cached") || first.optBoolean("refreshing"))) {
                    val updated = graph.repository.refresh(revalidate, cachePath)
                    if (first.optBoolean("refreshing") ||
                        first.optJSONArray("sections")?.toString() != updated.optJSONArray("sections")?.toString() ||
                        first.optInt("next_page") != updated.optInt("next_page") ||
                        first.optString("notice") != updated.optString("notice")) state.value = updated
                }
                state.error = ""
                state.loadedRevision = revision
                state.loadedCoreRevision = coreRevision
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                state.error = e.message ?: "加载失败"
            } finally {
                state.busy = false
            }
        }
    }
    return state
}

@Composable
fun Loading(state: PageData) {
    if (state.busy && state.value.length() == 0) {
        val c = LocalMobileColors.current
        val active by LocalLifecycleOwner.current.lifecycle.currentStateAsState()
        if (!LocalReducedMotion.current && active.isAtLeast(Lifecycle.State.RESUMED)) {
            val shimmer = rememberInfiniteTransition(label = "loading")
            val alpha = shimmer.animateFloat(.22f, .70f, infiniteRepeatable(tween(900), RepeatMode.Reverse), label = "loading highlight")
            Box(Modifier.fillMaxWidth().height(52.dp).clip(GlassShape).drawBehind {
                drawRect(Brush.horizontalGradient(listOf(c.subtle, c.raised.copy(alpha = alpha.value), c.subtle)))
            })
        } else Box(Modifier.fillMaxWidth().height(52.dp).background(c.subtle, GlassShape))
    }
    if (state.error.isNotBlank())
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                state.error,
                Modifier.weight(1f),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            TextButton({ state.reload() }) { Text("重试") }
        }
}
