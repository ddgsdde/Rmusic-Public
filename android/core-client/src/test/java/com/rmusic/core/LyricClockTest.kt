package com.rmusic.core

import org.junit.Assert.assertEquals
import org.junit.Test

class LyricClockTest {
    @Test fun openingTheReaderMidReportUsesTimeSinceThePhoneReceivedTheSample() {
        val timing = CoreProgressTiming()
        val coreTime = 1_796_402_518_668L
        val received = timing.observe(coreTime, 2_040)
        val clock = LyricClock()
        clock.report(10_000, 2_880, true, received)
        assertEquals(10_840L, clock.at(2_880))

        val delayed = timing.observe(coreTime + 1_000, 3_380)
        assertEquals(3_040L, delayed)
        clock.report(11_000, 3_380, true, delayed)
        assertEquals(11_340L, clock.at(3_380))

        val fromSnapshot = timing.sampleTime(coreTime + 2_000, 4_750)
        assertEquals(4_040L, fromSnapshot)
        clock.report(12_000, 4_750, true, fromSnapshot)
        assertEquals(12_710L, clock.at(4_750))
    }

    @Test fun progressKeepsAdvancingUntilTheExistingSnapshotFallbackCanRefresh() {
        val clock = LyricClock()
        clock.report(10_000, 1_000, true)
        assertEquals(13_700L, clock.at(4_700))
        clock.report(14_000, 5_000, true)
        assertEquals(14_000L, clock.at(5_000))
        assertEquals(18_500L, clock.at(14_000))
    }

    @Test fun freshRemoteSamplesCompensateForTransitWithoutReanchoringDuplicates() {
        val clock = LyricClock()
        clock.report(10_000, 1_000, true, 680)
        assertEquals(10_320L, clock.at(1_000))
        clock.report(10_000, 1_100, true, 680)
        assertEquals(10_420L, clock.at(1_100))
        clock.report(10_800, 2_000, true, 1_480)
        assertEquals(11_320L, clock.at(2_000))
        clock.report(11_340, 2_050, false, 1_150)
        assertEquals(11_340L, clock.at(2_100))
        clock.report(11_340, 2_200, true)
        assertEquals(11_340L, clock.at(2_200))
    }

    @Test fun latePacketsDoNotRewindTheRemoteLyric() {
        val clock = LyricClock()
        clock.report(10_000, 0, true)
        clock.report(10_520, 1_000, true, 520)
        assertEquals(11_000L, clock.at(1_000))
        clock.report(11_200, 2_000, true, 1_200)
        clock.report(12_400, 3_000, true, 2_400)
        assertEquals(13_200L, clock.at(3_200))
    }

    @Test fun sustainedDiscontinuityReanchorsAndPlaybackStopsWhenReportsDisappear() {
        val clock = LyricClock()
        clock.report(10_000, 0, true)
        clock.report(40_000, 1_000, true)
        assertEquals(11_000L, clock.at(1_000))
        clock.report(41_000, 2_000, true)
        assertEquals(41_000L, clock.at(2_000))
        assertEquals(45_500L, clock.at(8_000))
        clock.report(45_700, 8_100, false)
        assertEquals(45_700L, clock.at(9_000))
    }

    @Test fun confirmedTimingDriftIsCorrectedWithoutJumpingForwardOrBack() {
        for (drift in listOf(-1_100L, -400L, 400L, 1_100L)) {
            val clock = LyricClock()
            clock.report(10_000, 0, true)
            clock.report(11_000 + drift, 1_000, true)
            clock.report(12_000 + drift, 2_000, true)
            assertEquals(12_000L, clock.at(2_000))
            clock.report(13_000 + drift, 3_000, true)
            assertEquals(13_000 + if (drift > 0) 200L else -200L, clock.at(3_000))
            for (time in 4..8) clock.report(10_000L + time * 1_000 + drift, time * 1_000L, true)
            assertEquals(18_000 + drift, clock.at(8_000))
        }
    }
}
