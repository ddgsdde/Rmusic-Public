package com.rmusic.media

import android.media.AudioDeviceInfo

// Device IDs can be reissued as a headset switches between media and hands-free.
internal fun bluetoothMedia(type: Int) = when (type) {
    AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, AudioDeviceInfo.TYPE_BLE_HEADSET,
    AudioDeviceInfo.TYPE_BLE_SPEAKER, AudioDeviceInfo.TYPE_BLE_BROADCAST -> true
    else -> false
}

internal fun musicRoute(type: Int, rates: List<Int>): Boolean =
    type != AudioDeviceInfo.TYPE_BLUETOOTH_SCO &&
        (!bluetoothMedia(type) || rates.isEmpty() || rates.any { it >= 32000 })

internal fun playbackRates(type: Int, rates: List<Int>) =
    if (bluetoothMedia(type)) rates.filter { it >= 32000 } else rates

// PROPERTY_OUTPUT_SAMPLE_RATE may temporarily describe a communication mixer.
// This is an upper bound for choosing the stream, never a measured output rate.
internal fun defaultMusicRate(rate: Int?) = rate?.takeIf { it >= 32000 } ?: 48000
