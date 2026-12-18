package com.rmusic.core

import kotlin.math.abs
import kotlin.math.sign

/** Maps Core progress timestamps using the earliest arrival on this connection. */
class CoreProgressTiming {
    private var offset: Long? = null

    fun observe(serverMillis: Long, receivedAt: Long): Long {
        if (serverMillis <= 0) return receivedAt
        val arrivalOffset = receivedAt - serverMillis
        offset = minOf(offset ?: arrivalOffset, arrivalOffset)
        return sampleTime(serverMillis, receivedAt)
    }

    fun sampleTime(serverMillis: Long, receivedAt: Long): Long {
        val mapping = offset ?: return receivedAt
        return if (serverMillis > 0) minOf(serverMillis + mapping, receivedAt) else receivedAt
    }
}

/** Projects one remote playback instance between progress reports. */
class LyricClock {
    private var anchor = 0L
    private var anchorTime = 0L
    private var lastReportAt = 0L
    private var lastReport: Long? = null
    private var playing = false
    private var driftDirection = 0
    private var driftSince = 0L
    private var correction = 0L

    fun reset(position: Long, now: Long, moving: Boolean) {
        anchor = position
        anchorTime = now
        lastReportAt = now
        lastReport = position
        playing = moving
        driftDirection = 0
        correction = 0L
    }

    fun report(position: Long, now: Long, moving: Boolean, sampledAt: Long = now) {
        val sampleTime = minOf(sampledAt, now)
        val estimate = position + if (moving) (now - sampleTime).coerceAtMost(ReportWindow) else 0L
        if (lastReport == null || moving != playing || !moving && position != lastReport) {
            reset(estimate, now, moving)
            lastReport = position
            lastReportAt = sampleTime
            return
        }
        if (position == lastReport) return

        val predicted = at(now)
        val correctionLeft = correction - appliedCorrection(elapsed(now))
        val drift = estimate - predicted - correctionLeft
        val direction = when {
            drift > 260 -> 1
            drift < -260 -> -1
            else -> 0
        }
        // Require distinct reports in the same direction. A late packet must not move the lyric cursor.
        if (direction != 0 && direction == driftDirection && now - driftSince >= 700) {
            if (abs(estimate - predicted) >= 5_000) reset(estimate, now, moving)
            else {
                anchor = predicted
                anchorTime = now
                correction = estimate - predicted
                driftDirection = 0
            }
            lastReport = position
            lastReportAt = sampleTime
            return
        }
        if (driftDirection != direction) {
            driftDirection = direction
            driftSince = now
        }
        if (now - lastReportAt > ReportWindow) {
            anchor = predicted
            anchorTime = now
            correction = correctionLeft
        }
        lastReport = position
        lastReportAt = sampleTime
    }

    private fun elapsed(now: Long) = (minOf(now, lastReportAt + ReportWindow) - anchorTime).coerceAtLeast(0)

    private fun appliedCorrection(elapsed: Long) = minOf(abs(correction), elapsed / 5) * correction.sign

    fun at(now: Long): Long = if (playing) {
        val elapsed = elapsed(now)
        anchor + elapsed + appliedCorrection(elapsed)
    } else anchor
}

private const val ReportWindow = 4_500L
