package com.rmusic.nativeapp.playback

/** Monotonic for one playback segment. Only a new instance or an explicit seek resets it. */
internal class PlaybackCursor {
    var position = 0.0
        private set
    private var offset = 0.0

    fun reset(start: Double) {
        position = start.takeIf { it.isFinite() && it >= 0.0 } ?: 0.0
        offset = position
    }

    fun observe(positionMs: Long, absolute: Boolean) {
        if (positionMs < 0) return
        position = maxOf(position, positionMs / 1000.0 + if (absolute) 0.0 else offset)
    }
}
