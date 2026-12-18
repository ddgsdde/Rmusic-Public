package com.rmusic.core

import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class CoreRoutesTest {
    private val home = "http://192.168.1.2:8090"
    private val first = "https://music.example.org/core"
    private val second = "https://backup.example.org"
    private val routes = VerifiedRoutes(7, listOf(first, second))

    @Test fun lanAndMobilePreferDifferentRoutes() {
        assertEquals(listOf(home, first, second), routes.candidates("$home/", true))
        assertEquals(listOf(first, second, home), routes.candidates(home, false))
        assertEquals(listOf(first, second), routes.candidates("$first/", true))
    }

    @Test fun rejectReplayOrConflictAndRespectWithdrawal() {
        val withdrawn = VerifiedRoutes(8, emptyList())
        assertTrue(routes.accepts(routes))
        assertFalse(routes.accepts(routes.copy(endpoints = listOf(second))))
        assertTrue(routes.accepts(withdrawn))
        assertFalse(withdrawn.accepts(routes))
        assertEquals(listOf(home), withdrawn.candidates(home, false))
    }

    @Test fun wrongIdentityAndUnreachableEndpointFallThrough() = runBlocking {
        val attempts = mutableListOf<String>()
        val selected = chooseRoute(routes.candidates(home, true)) {
            attempts.add(it)
            if (it == first) throw IOException("unreachable")
            it == second
        }
        assertEquals(second, selected)
        assertEquals(listOf(home, first, second), attempts)
    }

    @Test(expected = IOException::class)
    fun noMatchDoesNotSelectUnverifiedAddress() {
        runBlocking { chooseRoute(routes.endpoints) { false } }
    }

    @Test(expected = CancellationException::class)
    fun cancelledProbeDoesNotCommitAStaleRoute() {
        runBlocking { chooseRoute(routes.endpoints) { throw CancellationException() } }
    }
}
