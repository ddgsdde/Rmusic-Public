package com.rmusic.nativeapp

import androidx.test.platform.app.InstrumentationRegistry
import com.rmusic.core.*
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Isolated loopback fixture only. adb reverse tcp:18979 tcp:18979 to the development Core. */
class CoreRouteAcceptanceTest {
    @Test fun pinVerifyPersistAndReconnect() = runBlocking<Unit> {
        val args = InstrumentationRegistry.getArguments()
        val password = args.getString("routes_qa")
        assumeTrue(!password.isNullOrBlank())
        val address = "http://127.0.0.1:18979"
        val status = CoreApi.inspect(address)
        val identity = CoreIdentity(status)
        val api = CoreApi(CoreSession(address, "", identity.id, "", "routes-qa", false, identity.publicKey))
        val auth = api.request("auth/login", "POST", json("username" to "routes-qa", "password" to password))
        val pinned = CoreApi(api.session.copy(token = auth.getString("token")))
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        try {
            val routes = CoreRoutes(context)
            routes.synchronize(pinned)
            assertFalse(CoreRoutes(context).synchronize(pinned))
            assertFalse(routes.select(pinned, localNetwork = false))
            assertEquals("routes-qa", pinned.request("auth/me").getString("username"))
            val wrong = CoreApi(pinned.session.copy(coreId = "different"))
            try {
                assertThrows(java.io.IOException::class.java) {
                    runBlocking { routes.select(wrong, localNetwork = true) }
                }
            } finally { wrong.close() }
        } finally {
            pinned.request("auth/logout", "POST")
            pinned.close()
            api.close()
        }
    }
}
