package com.rmusic.core

import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import okhttp3.*
import org.json.JSONObject

/**
 * JSON control only. Audio never rides this socket; group/scheduled output is deliberately absent.
 */
class EndpointSocket(
    private val api: CoreApi,
    private val endpoint: JSONObject,
    private val onCommand: suspend (JSONObject) -> Unit,
    private val eventsOnly: Boolean = false,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val client =
        api.http
            .newBuilder()
            .callTimeout(0, TimeUnit.SECONDS)
            .pingInterval(20, TimeUnit.SECONDS)
            .build()
    private var socket: WebSocket? = null
    private var reconnect: Job? = null
    private var generation = 0L
    private var retry = 0
    private val mutable = MutableStateFlow(false)
    val online = mutable.asStateFlow()

    private fun registration() = json(
        "type" to "register", "protocol_version" to 1, "endpoint" to endpoint,
        "rbp" to json("major" to 1, "minor" to 0, "transport" to "media_pull"),
    )

    fun connect() {
        reconnect?.cancel()
        val epoch = ++generation
        val target = try {
            api.url(if (eventsOnly) "api/v1/events" else "api/v1/bridge/events")
                .replaceFirst("https://", "wss://")
                .replaceFirst("http://", "ws://")
        } catch (_: IOException) {
            lost(epoch, false)
            return
        }
        socket =
            client.newWebSocket(
                Request.Builder()
                    .url(target)
                    .header("Authorization", "Bearer ${api.session.token}")
                    .build(),
                object : WebSocketListener() {
                    private var eventsReady = false

                    override fun onOpen(ws: WebSocket, response: Response) {
                        if (epoch != generation) {
                            ws.close(1000, "superseded")
                            return
                        }
                        if (eventsOnly) retry = 0
                        mutable.value = eventsOnly
                        if (!eventsOnly)
                            ws.send(registration().toString())
                    }

                    override fun onMessage(ws: WebSocket, text: String) {
                        if (
                            epoch != generation ||
                                text.length > (if (eventsOnly) 8 * 1024 * 1024 else 131072)
                        )
                            return
                        val value = runCatching { JSONObject(text) }.getOrNull() ?: return
                        if (!eventsOnly && value.text("type") == "registered") {
                            val rbp = value.optJSONObject("rbp")
                            if (value.text("endpoint_id") != endpoint.text("id") || value.optInt("protocol_version") != 1 ||
                                rbp == null || rbp.optInt("major") != 1 || rbp.optInt("minor", -1) != 0 ||
                                !rbp.optBoolean("negotiated") || rbp.text("transport") != "media_pull") {
                                ws.close(1002, "RBP 1.0 required")
                                return
                            }
                            retry = 0
                            mutable.value = true
                        } else if (!eventsOnly && (!mutable.value || value.text("type") == "register_error")) {
                            ws.close(1002, "RBP registration required")
                            return
                        }
                        scope.launch {
                            if (epoch != generation) return@launch
                            if (eventsOnly && !eventsReady) {
                                eventsReady = true
                                onCommand(json("type" to "connection_ready"))
                            }
                            onCommand(value)
                        }
                    }

                    override fun onFailure(ws: WebSocket, t: Throwable, response: Response?) {
                        lost(epoch, response?.code == 401)
                    }

                    override fun onClosing(ws: WebSocket, code: Int, reason: String) {
                        ws.close(1000, null)
                    }

                    override fun onClosed(ws: WebSocket, code: Int, reason: String) {
                        lost(epoch, false)
                    }
                },
            )
    }

    private fun lost(epoch: Long, unauthorized: Boolean) {
        if (epoch != generation) return
        mutable.value = false
        if (unauthorized) {
            scope.launch { onCommand(json("type" to "session_expired")) }
            return
        }
        reconnect?.cancel()
        reconnect = scope.launch {
            delay((1000L shl retry.coerceAtMost(5)).coerceAtMost(30000))
            retry++
            if (eventsOnly && retry == 2) onCommand(json("type" to "route_unreachable"))
            connect()
        }
    }

    fun reconnectIfNeeded(force: Boolean = false) {
        if (force || !online.value) {
            ++generation
            mutable.value = false
            socket?.cancel()
            connect()
        }
    }

    fun rename(name: String) {
        endpoint.put("name", name)
        if (!eventsOnly && online.value) send(registration())
    }

    fun send(value: JSONObject): Boolean = socket?.send(value.toString()) == true

    fun close() {
        ++generation
        reconnect?.cancel()
        socket?.close(1000, "client exit")
        socket = null
        mutable.value = false
        scope.cancel()
    }
}
