package com.rmusic.core

import java.io.IOException
import java.net.Proxy
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import okhttp3.*
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject

class CoreFailure(val status: Int, val code: String, message: String) : IOException(message)

class CoreApi(session: CoreSession, val http: OkHttpClient = client(session.corePublicKey.isNotEmpty())) {
    @Volatile var session = session
        private set
    private val logicalBase = session.address.trimEnd('/').toHttpUrl()
    @Volatile private var gateway = session.corePublicKey.takeIf(String::isNotEmpty)?.let { NativeCoreGateway(session) }
    val usingAlternate get() = gateway?.address?.trimEnd('/')?.let { it != session.address.trimEnd('/') } == true
    internal fun selectAddress(address: String): Boolean {
        if (gateway?.address == address) return false
        require(session.corePublicKey.isNotEmpty())
        gateway = NativeCoreGateway(session.copy(address = address))
        return true
    }

    // Earlier HTTPS sessions stored only the origin. Bind their key after authenticating
    // the original HTTPS connection, never on an untrusted HTTP discovery response.
    suspend fun upgradeSecureSession(status: JSONObject): Boolean {
        if (session.corePublicKey.isNotEmpty() || !logicalBase.isHttps ||
            status.text("core_id") != session.coreId || !status.child("capabilities").optBoolean("native_e2e_v1")) return false
        val key = status.text("core_public_key")
        if (key.isBlank()) return false
        val pinned = session.copy(corePublicKey = key)
        // A reverse proxy may support HTTPS but omit the native WebSocket upgrade.
        val candidate = CoreApi(pinned.copy(token = ""), http)
        val identity = try {
            kotlinx.coroutines.withTimeoutOrNull(3500) { CoreIdentity(candidate.request("status")) }
        } catch (_: IOException) { null }
        if (identity != CoreIdentity(pinned.coreId, key)) return false
        session = pinned
        gateway = NativeCoreGateway(pinned)
        return true
    }

    val base get() = gateway?.base() ?: logicalBase

    fun url(path: String): String {
        val transport = base
        if (path.startsWith("http")) {
            val target = path.toHttpUrl()
            if (target.originMatches(transport)) return target.toString()
            require(target.originMatches(logicalBase)) { "拒绝跨Core地址发送凭据" }
            if (gateway == null) return target.toString()
            val logicalPath = logicalBase.encodedPath.trimEnd('/')
            val suffix = target.encodedPath.removePrefix(logicalPath)
            require(suffix.startsWith('/')) { "无效的 Core 请求路径" }
            return transport.newBuilder()
                .encodedPath(transport.encodedPath.trimEnd('/') + suffix)
                .encodedQuery(target.encodedQuery)
                .build().toString()
        }
        return "${transport.toString().trimEnd('/')}/${path.trimStart('/')}"
    }

    private fun HttpUrl.originMatches(other: HttpUrl) =
        scheme == other.scheme && host == other.host && port == other.port

    suspend fun request(
        path: String,
        method: String = "GET",
        body: JSONObject? = null,
    ): JSONObject =
        withContext(Dispatchers.IO) {
            val req = Request.Builder().url(url("api/v1/${path.trimStart('/')}"))
            // Identity preflight is public: do not disclose the saved token to a replaced Core.
            if (session.token.isNotEmpty() && path.substringBefore('?') != "status")
                req.header("Authorization", "Bearer ${session.token}")
            if (method != "GET")
                req.method(
                    method,
                    (body?.toString() ?: "{}").toRequestBody("application/json".toMediaType()),
                )
            http.newCall(req.build()).await().use { response ->
                if ((response.body?.contentLength() ?: 0) > 8 * 1024 * 1024)
                    throw IOException("Core响应过大，请缩小分页")
                val source = response.body?.source()
                source?.request(8 * 1024 * 1024 + 1L)
                val bytes = source?.buffer?.readByteArray() ?: byteArrayOf()
                if (bytes.size > 8 * 1024 * 1024) throw IOException("Core响应过大，请缩小分页")
                val text = bytes.toString(Charsets.UTF_8)
                val value = runCatching {
                    if (text.trimStart().startsWith("[")) json("items" to JSONArray(text))
                    else JSONObject(text)
                }
                    .getOrElse { JSONObject() }
                if (!response.isSuccessful)
                    throw CoreFailure(
                        response.code,
                        value.child("error").text("code"),
                        value.child("error").text("message", "Core请求失败（${response.code}）"),
                    )
                value
            }
        }

    suspend fun textFile(path: String, maximum: Int = 2 * 1024 * 1024): String =
        withContext(Dispatchers.IO) {
            val request =
                Request.Builder()
                    .url(url("api/v1/$path"))
                    .header("Authorization", "Bearer ${session.token}")
                    .build()
            http.newCall(request).await().use { r ->
                if (!r.isSuccessful) throw IOException("文件读取失败（${r.code}）")
                val source = r.body?.source() ?: throw IOException("Core未返回文件")
                source.request(maximum + 1L)
                val bytes = source.buffer.readByteArray()
                require(bytes.size <= maximum) { "文件超过大小上限" }
                bytes.toString(Charsets.UTF_8)
            }
        }

    suspend fun measureConnection(): Pair<Long, Double> {
        val mark = kotlin.time.TimeSource.Monotonic.markNow()
        request("connection-probe")
        val latency = mark.elapsedNow().inWholeMilliseconds
        val speed = withContext(Dispatchers.IO) {
            val request = Request.Builder().url(url("api/v1/connection-probe/payload"))
                .header("Authorization", "Bearer ${session.token}").build()
            val start = kotlin.time.TimeSource.Monotonic.markNow()
            http.newCall(request).await().use { response ->
                if (!response.isSuccessful) throw IOException("测速失败（${response.code}）")
                val body = response.body?.source() ?: throw IOException("Core 未返回测速数据")
                val limit = 1024L * 1024L
                var received = 0L
                val buffer = ByteArray(8192)
                while (received < limit) {
                    val count = body.read(buffer, 0, minOf(buffer.size.toLong(), limit - received).toInt())
                    if (count < 0) break
                    received += count
                }
                require(received == limit) { "测速响应不完整" }
                received * 8.0 / start.elapsedNow().inWholeMicroseconds.coerceAtLeast(1)
            }
        }
        return latency to speed
    }

    suspend fun mediaUrl(track: Track): String {
        val path = request("library/tracks/${pathId(track.id)}/ticket").text("api_path")
        require(path.startsWith("api/v1/media/") && path.contains("ticket=")) { "Core未返回媒体授权" }
        return url(path)
    }

    suspend fun command(zone: String, action: String, body: JSONObject = JSONObject()) =
        request("zones/${pathId(zone)}/$action", "POST", body)

    suspend fun queue(zone: String, tracks: List<Track>, index: Int = 0, continuation: JSONObject? = null): JSONObject {
        require(tracks.size in 1..10000 && index in tracks.indices)
        val queued =
            request(
                "zones/${pathId(zone)}/queue",
                "PUT",
                json("track_ids" to JSONArray(tracks.map { it.id }), "queue_index" to index).apply {
                    if (continuation != null) put("artist_continuation", continuation)
                },
            )
        if (queued.text("status") == "playing" && queued.text("playback_id").isNotBlank())
            return queued
        return command(zone, "play", json("queue_index" to index))
    }

    fun image(path: String): String? =
        when {
            path.isBlank() -> null
            path.startsWith("/api/") -> url(path)
            logicalBase.encodedPath.trimEnd('/').isNotEmpty() &&
                path.startsWith(logicalBase.encodedPath.trimEnd('/') + "/api/") ->
                url(path.removePrefix(logicalBase.encodedPath.trimEnd('/')))
            path.startsWith("https://") -> path
            else -> null
        }

    fun close() {
        http.dispatcher.cancelAll()
        http.connectionPool.evictAll()
    }

    companion object {
        fun client(loopback: Boolean = false) =
            OkHttpClient.Builder()
                .connectTimeout(10, TimeUnit.SECONDS)
                .readTimeout(30, TimeUnit.SECONDS)
                .callTimeout(45, TimeUnit.SECONDS)
                .followRedirects(false)
                .apply { if (loopback) proxy(Proxy.NO_PROXY) }
                .build()

        private fun anonymousSession(address: String): CoreSession {
            val normalized = address.trim().trimEnd('/').removeSuffix("/api/v1")
            val uri = normalized.toHttpUrl()
            require(uri.scheme == "https" || isPrivateHost(uri.host)) { "外部 Core 需要 HTTPS 地址" }
            return CoreSession(normalized, "", "", "", "", false)
        }

        suspend fun inspect(address: String): JSONObject {
            val api = CoreApi(anonymousSession(address))
            try { return api.request("status") } finally { api.close() }
        }

        private fun encryptedSession(session: CoreSession, status: JSONObject, expected: CoreIdentity?): CoreSession {
            val identity = CoreIdentity(status)
            require(expected == null || expected == identity) { "Core 身份已变化，请重新选择 Core" }
            val address = session.address.toHttpUrl()
            if (address.isHttps || isLoopback(address.host))
                return session
            if (!status.child("capabilities").optBoolean("native_e2e_v1") || identity.publicKey.isBlank())
                throw CoreFailure(426, "encrypted_login_required", "此 Core 需要有效的 HTTPS 地址登录")
            require(identity.id.isNotBlank()) { "Core 未返回原生连接身份" }
            return session.copy(coreId = identity.id, corePublicKey = identity.publicKey)
        }

        private fun isLoopback(host: String): Boolean =
            host == "localhost" || host == "::1" ||
                (host.startsWith("127.") && host.split('.').size == 4 && host.split('.').all { it.toIntOrNull() in 0..255 })

        suspend fun setup(address: String, username: String, password: String, bootstrap: String, expected: CoreIdentity? = null) {
            val status = inspect(address)
            val api = CoreApi(encryptedSession(anonymousSession(address), status, expected))
            try {
                api.request("setup", "POST", json(
                    "username" to username.trim(), "password" to password, "bootstrap_token" to bootstrap,
                ))
            } finally { api.close() }
        }

        suspend fun login(
            address: String,
            username: String,
            password: String,
            totp: String = "",
            expected: CoreIdentity? = null,
        ): Pair<CoreApi, JSONObject> {
            val status = inspect(address)
            require(status.optBoolean("initialized")) { "请先在Core网页完成初始化" }
            val secured = encryptedSession(anonymousSession(address), status, expected)
            val loginClient = CoreApi(secured)
            val value =
                try {
                    loginClient.request(
                        "auth/login",
                        "POST",
                        json("username" to username.trim(), "password" to password, "totp" to totp),
                    )
                } finally {
                    loginClient.close()
                }
            val authenticated =
                CoreApi(
                    secured.copy(token = value.text("token"), coreId = status.text("core_id"), username = username)
                )
            val user =
                try {
                    authenticated.request("auth/me")
                } finally {
                    authenticated.close()
                }
            val session = authenticated.session.copy(
                userId = user.text("id"),
                username = user.text("username", username),
                admin = user.text("role") == "admin",
            )
            require(
                session.token.isNotEmpty() &&
                    session.coreId.isNotEmpty() &&
                    session.userId.isNotEmpty()
            ) {
                "Core登录响应不完整"
            }
            return CoreApi(session) to status
        }

        fun isPrivateHost(host: String): Boolean {
            val parts = host.split('.')
            val numbers = parts.mapNotNull(String::toIntOrNull)
            val ipv4 = parts.size == 4 && numbers.size == 4 && numbers.all { it in 0..255 }
            return host == "localhost" ||
                host == "::1" ||
                host.endsWith(".local") ||
                host.contains(':') &&
                    (host.startsWith("fd", true) || host.startsWith("fc", true)) ||
                ipv4 &&
                    (numbers[0] in setOf(10, 127) ||
                        numbers[0] == 100 && numbers[1] in 64..127 ||
                        numbers[0] == 192 && numbers[1] == 168 ||
                        numbers[0] == 172 && numbers[1] in 16..31)
        }
    }
}

suspend fun Call.await(): Response = suspendCancellableCoroutine { continuation ->
    continuation.invokeOnCancellation { cancel() }
    enqueue(
        object : Callback {
            override fun onFailure(call: Call, e: IOException) {
                if (continuation.isActive) continuation.resumeWithException(e)
            }

            override fun onResponse(call: Call, response: Response) {
                if (continuation.isActive)
                    continuation.resume(response) { _, value, _ -> value.close() }
                else response.close()
            }
        }
    )
}
