package com.rmusic.media

import android.media.AudioDeviceInfo.*
import org.junit.Assert.*
import org.junit.Test

class MusicRouteTest {
    @Test fun neverOfferHandsFreeForMusic() {
        assertFalse(musicRoute(TYPE_BLUETOOTH_SCO, listOf(8000, 16000)))
        assertFalse(musicRoute(TYPE_BLUETOOTH_SCO, emptyList()))
        assertFalse(musicRoute(TYPE_BLE_HEADSET, listOf(16000, 24000)))
        assertTrue(musicRoute(TYPE_BLE_HEADSET, emptyList()))
    }

    @Test fun voiceClockCannotBecomeAMusicCeiling() {
        assertEquals(48000, defaultMusicRate(16000))
        assertEquals(44100, defaultMusicRate(44100))
        assertEquals(listOf(44100, 48000), playbackRates(TYPE_BLE_HEADSET, listOf(16000, 44100, 48000)))
        assertTrue(playbackRates(TYPE_BLUETOOTH_A2DP, listOf(16000)).isEmpty())
        assertEquals(listOf(16000), playbackRates(TYPE_USB_HEADSET, listOf(16000)))
    }
}
