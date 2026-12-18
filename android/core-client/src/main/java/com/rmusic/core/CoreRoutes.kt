package com.rmusic.core

import android.content.Context
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.json.JSONObject

/** Only constructed from the native verifier's normalized output. */
internal data class VerifiedRoutes(val revision: Long, val endpoints: List<String>) {
    fun accepts(next: VerifiedRoutes) = next.revision > revision || next == this

    fun candidates(original: String, localNetwork: Boolean): List<String> {
        val home = original.trimEnd('/')
        val lan = CoreApi.isPrivateHost(home.toHttpUrl().host)
        // Retain the user's original address, but never append an old advertised list.
        val ordered = if (localNetwork && lan) listOf(home) + endpoints else endpoints + home
        return ordered.map { it.trimEnd('/') }.distinct()
    }
}

internal suspend fun chooseRoute(
    addresses: List<String>,
    probe: suspend (String) -> Boolean,
): String {
    for (address in addresses) {
        val ok = try {
            withTimeoutOrNull(3500) { probe(address) } ?: false
        } catch (_: IOException) {
            false
        }
        if (ok) return address
    }
    throw IOException("未能连接已绑定的 Core，稍后会自动重试")
}

/** A signed snapshot is cached separately from user credentials and reverified after restart. */
class CoreRoutes(context: Context) {
    private val storage = context.getSharedPreferences("signed-core-routes-v1", Context.MODE_PRIVATE)

    private fun key(session: CoreSession) = stableHash(session.coreId + ":" + session.corePublicKey)

    private fun verify(session: CoreSession, raw: String?): VerifiedRoutes? {
        if (!NativeCoreGateway.loaded || raw.isNullOrBlank() || raw.length > 32768 || session.corePublicKey.isEmpty()) return null
        val checked = NativeCoreGateway.verifyRoutes(raw, session.coreId, session.corePublicKey) ?: return null
        val result = JSONObject(checked)
        val urls = result.getJSONArray("endpoints")
        return VerifiedRoutes(result.getLong("revision"), List(urls.length()) { urls.getString(it) })
    }

    private fun saved(session: CoreSession) = verify(session, storage.getString(key(session), null))

    suspend fun select(api: CoreApi, localNetwork: Boolean): Boolean {
        val session = api.session
        if (session.corePublicKey.isEmpty()) return false
        val routes = withContext(Dispatchers.IO) { saved(session) } ?: VerifiedRoutes(0, emptyList())
        val candidates = routes.candidates(session.address, localNetwork)
        val selected = chooseRoute(candidates) { address ->
            // The native TLS gateway pins the server key. Never send a token on this probe.
            val candidate = CoreApi(session.copy(address = address, token = ""), api.http)
            CoreIdentity(candidate.request("status")) == CoreIdentity(session.coreId, session.corePublicKey)
        }
        return api.selectAddress(selected)
    }

    suspend fun synchronize(api: CoreApi): Boolean = withContext(Dispatchers.IO) {
        val session = api.session
        if (session.corePublicKey.isEmpty()) return@withContext false
        val raw = api.request("connection-info").toString()
        val next = verify(session, raw) ?: throw IOException("Core 连接清单签名无效")
        synchronized(storage) {
            val old = saved(session)
            if (old != null && !old.accepts(next)) throw IOException("拒绝过期或冲突的 Core 连接清单")
            if (old == next) return@synchronized false
            if (!storage.edit().putString(key(session), raw).commit()) throw IOException("无法保存 Core 连接清单")
            old?.endpoints != next.endpoints
        }
    }
}
