package com.rmusic.nativeapp.playback

import org.junit.Assert.assertEquals
import org.junit.Test

class PlaybackCursorTest {
    @Test fun decoderResetAndRebufferingCannotRewind() {
        val cursor = PlaybackCursor()
        cursor.reset(34.5)
        cursor.observe(0, absolute = true)
        assertEquals(34.5, cursor.position, 0.0)
        cursor.observe(36_000, absolute = true)
        cursor.observe(1_200, absolute = true)
        assertEquals(36.0, cursor.position, 0.0)
    }

    @Test fun transcodedReopenAndSwitchToCompleteCacheKeepTheSameTimeline() {
        val cursor = PlaybackCursor()
        cursor.reset(51.0)
        cursor.observe(1_250, absolute = false)
        assertEquals(52.25, cursor.position, 0.0)
        cursor.reset(cursor.position)
        cursor.observe(0, absolute = true)
        cursor.observe(54_500, absolute = true)
        assertEquals(54.5, cursor.position, 0.0)
    }

    @Test fun intentionalBackwardSeekAndNewTrackMayMoveBack() {
        val cursor = PlaybackCursor()
        cursor.reset(110.0)
        cursor.reset(2.5)
        cursor.observe(3_000, absolute = true)
        assertEquals(3.0, cursor.position, 0.0)
        cursor.reset(0.0)
        assertEquals(0.0, cursor.position, 0.0)
    }
}
