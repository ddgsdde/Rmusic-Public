package com.rmusic.nativeapp

import android.app.Application
import androidx.media3.common.util.UnstableApi
import com.rmusic.core.*
import com.rmusic.media.*
import com.rmusic.nativeapp.playback.OfflineHistory
import com.rmusic.nativeapp.playback.PlaybackRecovery
import com.rmusic.nativeapp.playback.PlaybackRuntime
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

@UnstableApi
class RMusicApplication : Application() {
    lateinit var graph: AppGraph
        private set

    override fun onCreate() {
        super.onCreate()
        graph = AppGraph(this)
    }
}

@UnstableApi
class AppGraph(val application: Application) {
    val scope =
        CoroutineScope(
            SupervisorJob() +
                Dispatchers.Main.immediate +
                CoroutineExceptionHandler { _, error -> report(error.message ?: "后台任务失败，请重试") }
        )
    val preferences = LocalPreferences(application)
    val connectivity = Connectivity(application)
    val vault = SessionVault(application)
    val mediaCache = MediaCache(application, preferences.musicBytes)
    val devices = OutputDevices(application, preferences)
    val repository = MusicRepository(application)
    private val active = MutableStateFlow<CoreApi?>(null)
    val api = active.asStateFlow()
    private val loadingSession = MutableStateFlow(true)
    val restoring = loadingSession.asStateFlow()
    private val failure = MutableStateFlow("")
    val connectionError = failure.asStateFlow()
    private val entry = MutableStateFlow<CoreEntry?>(null)
    val coreEntry = entry.asStateFlow()
    private val feedback = MutableStateFlow("")
    val notice = feedback.asStateFlow()
    val history = OfflineHistory(this)
    val recovery = PlaybackRecovery(this)
    val runtime = PlaybackRuntime(this)
    val downloads = Downloads(this)
    val images by lazy { artworkLoader() }
    private val visibleActivities = mutableSetOf<MainActivity>()
    private val routes = CoreRoutes(application)
    private var routeSync: Job? = null
    private var reconnect: Job? = null
    private val needsTransport get() = runtime.foreground || preferences.backgroundControl ||
        runtime.state.value.playing || runtime.state.value.buffering
    @Volatile private var verified = false

    enum class CoreEntry { Reconnecting, NeedsLogin }

    fun foreground(activity: MainActivity) {
        if (!visibleActivities.add(activity) || visibleActivities.size != 1) return
        runtime.foreground = true
        history.requestSync()
        if (!verified) recoverConnection() else active.value?.let { syncRoutes(it) }
        if (preferences.resumeDownloads) downloads.resumeInterrupted()
    }

    fun background(activity: MainActivity) {
        if (!visibleActivities.remove(activity) || visibleActivities.isNotEmpty()) return
        runtime.checkpoint()
        runtime.foreground = false
        history.suspendRetries()
        if (needsTransport) return
        reconnect?.cancel()
        reconnect = null
    }

    fun retryConnection() {
        reconnect?.cancel()
        reconnect = null
        verified = false
        if (entry.value != null) entry.value = CoreEntry.Reconnecting
        recoverConnection()
    }

    fun syncRoutes(a: CoreApi, refresh: Boolean = false) {
        if (active.value !== a || !verified || a.session.corePublicKey.isEmpty()) return
        if (routeSync?.isActive == true && !refresh) return
        routeSync?.cancel()
        routeSync = scope.launch {
            try {
                if (refresh) delay(200)
                val changed = withTimeoutOrNull(10000) { routes.synchronize(a) } ?: return@launch
                if (changed && (a.usingAlternate || !connectivity.onLan())) reselectRoute(a)
            } catch (e: CancellationException) {
                throw e
            } catch (_: java.io.IOException) {
                // Keep the last verified document on transport failure or legacy Core.
                android.util.Log.w("CoreRoutes", "连接地址暂未同步，保留已验证地址")
            }
        }
    }

    fun reselectRoute(a: CoreApi) {
        if (active.value !== a || !verified || !needsTransport) return
        retryConnection()
    }

    private fun recoverConnection() {
        if (!needsTransport || !connectivity.online() || verified ||
            entry.value == CoreEntry.NeedsLogin || reconnect?.isActive == true) return
        val a = active.value ?: return
        reconnect = scope.launch {
            var attempt = 0
            while (isActive && needsTransport && active.value === a && !verified) {
                try {
                    val changed = routes.select(a, connectivity.onLan())
                    val legacy = if (a.session.corePublicKey.isBlank()) a.request("status") else null
                    if (legacy != null) {
                        val coreId = legacy.text("core_id")
                        if (coreId.isBlank()) throw java.io.IOException("暂未收到有效的 Core 状态")
                        require(coreId == a.session.coreId) { "Core 身份已改变，请检查地址" }
                    }
                    require(a.request("auth/me").text("id") == a.session.userId) { "登录身份已改变" }
                    if (legacy != null && a.upgradeSecureSession(legacy)) {
                        withContext(Dispatchers.IO) { vault.save(a.session) }
                    }
                    verified = true
                    failure.value = ""
                    entry.value = null
                    runtime.connect(a, changed)
                    syncRoutes(a)
                    history.requestSync()
                    if (preferences.resumeDownloads && runtime.foreground)
                        downloads.resumeInterrupted()
                } catch (e: Exception) {
                    if (e is CancellationException) throw e
                    failure.value = e.message ?: "Core暂时无法连接，缓存仍可用"
                    if (
                        e is IllegalArgumentException ||
                            e is CoreFailure && e.status in setOf(401, 403)
                    ) {
                        if (entry.value != null) entry.value = CoreEntry.NeedsLogin
                        break
                    }
                    delay((2000L shl attempt.coerceAtMost(4)).coerceAtMost(30000))
                    attempt++
                }
            }
        }
    }

    init {
        scope.launch {
            var lastNetwork: String? = null
            connectivity.changes().collect { network ->
                val switched = lastNetwork != null && network.network != lastNetwork
                lastNetwork = network.network
                if (switched || !network.available) {
                    routeSync?.cancel()
                    verified = false
                    reconnect?.cancel()
                    reconnect = null
                    history.suspendRetries()
                    if (!network.available && active.value != null)
                        failure.value = "网络已断开，可使用本机离线音乐"
                }
                if (!network.available) return@collect
                if (!verified) recoverConnection()
                else {
                    history.requestSync()
                    runtime.networkChanged()
                    if (runtime.foreground && preferences.resumeDownloads) downloads.resumeInterrupted()
                }
            }
        }
        scope.launch {
            try {
                vault.load()?.let { session ->
                    val saved = CoreApi(session)
                    entry.value = CoreEntry.Reconnecting
                    useAccount(saved)
                    if (!connectivity.online()) failure.value = "网络已断开，联网后会自动重连"
                    recoverConnection()
                }
            } finally {
                loadingSession.value = false
            }
        }
    }

    suspend fun initialize(address: String, user: String, password: String, token: String, expected: CoreIdentity? = null) {
        CoreApi.setup(address, user, password, token, expected)
        login(address, user, password, expected = expected)
    }

    suspend fun login(address: String, user: String, password: String, totp: String = "", expected: CoreIdentity? = null) {
        val (api, _) = CoreApi.login(address, user, password, totp, expected)
        attach(api)
    }

    private suspend fun attach(next: CoreApi) {
        val status = next.request("status")
        require(status.text("core_id") == next.session.coreId) { "此地址指向另一台Core，请检查连接" }
        val me = next.request("auth/me")
        require(me.text("id") == next.session.userId) { "登录身份已变化，请重新登录" }
        next.upgradeSecureSession(status)
        routeSync?.cancel()
        withContext(Dispatchers.IO) { vault.save(next.session) }
        reconnect?.cancel()
        reconnect = null
        verified = true
        downloads.cancel()
        runtime.disconnect()
        active.value?.close()
        useAccount(next)
        failure.value = ""
        entry.value = null
        runtime.connect(next)
        syncRoutes(next)
    }

    private fun useAccount(next: CoreApi) {
        repository.open(next)
        downloads.selectNamespace(next.session.cacheNamespace)
        history.select(next.session.cacheNamespace)
        recovery.select(next.session.cacheNamespace)
        runtime.accountOnly(next)
        active.value = next
    }

    fun logout() {
        scope.launch {
            reconnect?.cancel()
            routeSync?.cancel()
            verified = false
            downloads.cancel()
            runtime.disconnect()
            active.value?.let {
                runCatching { it.request("auth/logout", "POST") }
                it.close()
            }
            history.select("")
            recovery.select("")
            active.value = null
            entry.value = null
            failure.value = ""
            feedback.value = ""
            downloads.selectNamespace("")
            withContext(Dispatchers.IO) { vault.clear() }
            repository.clearMemory()
        }
    }

    fun report(message: String) {
        feedback.value = message
    }

    fun sessionExpired() {
        verified = false
        failure.value = "Core 会话已过期，请重新登录"
    }
}
