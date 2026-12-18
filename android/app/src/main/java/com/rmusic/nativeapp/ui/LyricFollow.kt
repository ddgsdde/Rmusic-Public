package com.rmusic.nativeapp.ui

import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.*
import kotlin.math.abs
import kotlin.math.exp

/** Critically damped motion that follows the active lyric line. */
@Composable
internal fun FollowLyric(
    list: LazyListState, index: Int, anchor: Float, following: Boolean, reduced: Boolean,
    layout: Any? = null,
) {
    var velocity by remember(list) { mutableFloatStateOf(0f) }
    LaunchedEffect(list, index, anchor, following, reduced, layout) {
        if (!following || index < 0) {
            velocity = 0f
            return@LaunchedEffect
        }
        val firstFrame = withFrameNanos { it }
        fun distance(): Float? {
            val info = list.layoutInfo
            val item = info.visibleItemsInfo.firstOrNull { it.index == index } ?: return null
            val available = info.viewportEndOffset - info.viewportStartOffset - item.size
            return item.offset - (info.viewportStartOffset + available * anchor)
        }
        if (reduced || distance() == null) {
            velocity = 0f
            list.scrollToItem(index)
            distance()?.let { list.scrollBy(it) }
            return@LaunchedEffect
        }
        list.scroll {
            var previous = firstFrame
            var remaining = distance() ?: return@scroll
            while (abs(remaining) > .5f || abs(velocity) > 4f) {
                val now = withFrameNanos { it }
                val dt = ((now - previous) / 1_000_000_000f).coerceIn(0f, .05f)
                previous = now
                val rate = 12f
                val decay = exp(-rate * dt)
                val delta = -remaining
                val slope = velocity + rate * delta
                val shift = remaining + (delta + slope * dt) * decay
                velocity = (velocity - rate * slope * dt) * decay
                if (scrollBy(shift) == 0f && abs(shift) > .5f) break
                remaining = distance() ?: break
            }
            velocity = 0f
        }
    }
}
