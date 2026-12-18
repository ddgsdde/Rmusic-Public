package com.rmusic.nativeapp

import androidx.test.platform.app.InstrumentationRegistry
import com.rmusic.core.CoreApi
import com.rmusic.core.CoreSession
import com.rmusic.core.SessionVault
import com.rmusic.core.text
import kotlinx.coroutines.runBlocking
import org.junit.Test

/** Attaches the fixture account for a silent device UI acceptance run. */
class LibraryCurateAcceptanceTest {
    @Test
    fun connectToIsolatedCore() = runBlocking {
        val args = InstrumentationRegistry.getArguments()
        val address = requireNotNull(args.getString("fixtureAddress"))
        check(address == "http://127.0.0.1:18876")
        val status = CoreApi.inspect(address)
        val session = CoreSession(address, requireNotNull(args.getString("fixtureToken")),
            status.text("core_id"), "", "", false)
        val api = CoreApi(session)
        try {
            val me = api.request("auth/me")
            check(me.text("username") == "metadata-qa")
            check(api.request("library/metadata/review?filter=all").optInt("total") == 4)
            SessionVault(InstrumentationRegistry.getInstrumentation().targetContext)
                .save(session.copy(userId = me.text("id"), username = "metadata-qa", admin = true))
        } finally {
            api.close()
        }
    }
}
