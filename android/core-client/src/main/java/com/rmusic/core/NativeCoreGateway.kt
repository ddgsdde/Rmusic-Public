package com.rmusic.core

import java.io.IOException
import java.util.concurrent.TimeUnit
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl

internal class NativeCoreGateway(private val session: CoreSession) {
    val address get() = session.address
    private var gateway: HttpUrl? = null
    private var checkedAt = 0L

    @Synchronized
    fun base(): HttpUrl {
        val now = System.nanoTime()
        gateway?.let { if (now - checkedAt < TimeUnit.MINUTES.toNanos(2)) return it }
        val address = if (loaded) open(session.address, session.coreId, session.corePublicKey) else null
        val current = address?.toHttpUrl() ?: throw IOException("无法建立 Core 原生加密连接")
        gateway = current
        checkedAt = now
        return current
    }

    companion object {
        val loaded = runCatching { System.loadLibrary("rmusic_android_core") }.isSuccess

        @JvmStatic
        external fun verifyRoutes(raw: String, identity: String, key: String): String?

        @JvmStatic
        external fun open(address: String, identity: String, key: String): String?
    }
}
