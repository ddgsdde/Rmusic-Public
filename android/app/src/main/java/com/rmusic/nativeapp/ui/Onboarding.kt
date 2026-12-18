@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.foundation.shape.RoundedCornerShape
import coil3.compose.AsyncImage
import com.rmusic.nativeapp.R
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.rmusic.core.CoreApi
import com.rmusic.core.CoreIdentity
import com.rmusic.nativeapp.AppGraph
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
internal fun LaunchScreen() {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
            CoreGlyph(Modifier.size(52.dp))
            Text("R-Music", style = display(30, 36))
        }
    }
}

@Composable
internal fun CoreReconnectScreen(
    address: String,
    waiting: Boolean,
    detail: String,
    retry: () -> Unit,
    switch: () -> Unit,
    offline: () -> Unit,
) {
    Box(Modifier.fillMaxSize().systemBarsPadding().padding(20.dp), contentAlignment = Alignment.Center) {
        Column(Modifier.widthIn(max = 420.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            CoreGlyph(Modifier.size(52.dp))
            Text(if (waiting) "正在重连 Core" else "Core 需要重新验证", style = display(30, 36))
            Text(address, color = LocalMobileColors.current.secondary)
            Text(detail.ifBlank { "连接成功后会自动进入。" }, color = LocalMobileColors.current.secondary)
            if (waiting) LinearProgressIndicator(Modifier.fillMaxWidth())
            Button(if (waiting) retry else switch, Modifier.fillMaxWidth()) {
                Text(if (waiting) "立即重试" else "重新登录")
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                TextButton(offline) { Text("本机离线音乐") }
                TextButton(switch) { Text("选择其他 Core") }
            }
        }
    }
}

@Composable
internal fun CoreOnboarding(
    graph: AppGraph, savedAddress: String = "", onExit: (() -> Unit)? = null,
    onConnected: () -> Unit = {},
) {
    var step by rememberSaveable { mutableStateOf("core") }
    var address by rememberSaveable { mutableStateOf(savedAddress) }
    var username by rememberSaveable { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var secondary by remember { mutableStateOf("") }
    var initialized by rememberSaveable { mutableStateOf(true) }
    var inspectedId by rememberSaveable { mutableStateOf("") }
    var inspectedKey by rememberSaveable { mutableStateOf("") }
    var mode by rememberSaveable { mutableStateOf("password") }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    fun back() { password = ""; secondary = ""; problem = ""; step = "core" }
    fun request(block: suspend () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            problem = ""
            try { block() }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { problem = e.message ?: "连接失败" }
            finally { busy = false }
        }
    }
    val goLogin = {
        request {
            val candidate = address.trim()
            val status = CoreApi.inspect(candidate)
            val identity = CoreIdentity(status)
            inspectedId = identity.id
            inspectedKey = identity.publicKey
            initialized = status.optBoolean("initialized")
            mode = if (initialized) "password" else "setup"
            step = "login"
        }
    }
    val savedError by graph.connectionError.collectAsStateWithLifecycle()
    val goBack: (() -> Unit)? = if (busy) null else if (step == "core") onExit else ({ back() })
    BackHandler(goBack != null) { goBack?.invoke() }
    Column(Modifier.fillMaxSize().systemBarsPadding().imePadding()) {
        MobileAppBar(when (step) { "login" -> "登录 R-Music"; "offline" -> "离线模式"; else -> "发现 Core" },
            onBack = goBack)
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp)) {
            if (step != "offline") {
                val art = if (step == "login")
                    address.trim().trimEnd('/').removeSuffix("/api/v1") + "/api/v1/login-art" else null
                Box(Modifier.fillMaxWidth().heightIn(max = 164.dp).aspectRatio(2.45f).clip(RoundedCornerShape(22.dp))) {
                    AsyncImage(R.drawable.coast_sea, null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
                    if (art != null) AsyncImage(art, null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
                }
            }
            when (step) {
                "core" -> {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        CoreGlyph(Modifier.size(36.dp))
                        Text("选择 Core", style = display(30, 36))
                    }
                    Text("选择局域网节点，或手动输入 Core 地址。", color = LocalMobileColors.current.secondary)
                    CoreDiscovery { candidate -> if (!busy) address = candidate }
                    GlassPanel {
                        StudioField(address, { address = it }, "Core 地址",
                            options = KeyboardOptions(keyboardType = KeyboardType.Uri))
                        Spacer(Modifier.height(10.dp))
                        Button(goLogin, Modifier.fillMaxWidth(), enabled = !busy && address.isNotBlank()) {
                            Text(if (busy) "正在连接…" else "下一步 · 登录")
                        }
                        TextButton({ step = "offline" }, enabled = !busy) { Text("离线模式") }
                    }
                }
                "login" -> {
                    StudioTabs(mode, if (initialized) listOf("password" to "密码登录", "2fa" to "两步验证")
                        else listOf("setup" to "创建管理员"), change = { mode = it; secondary = "" })
                    GlassPanel {
                        Column(verticalArrangement = Arrangement.spacedBy(11.dp)) {
                            StudioField(username, { username = it }, "用户名")
                            StudioField(password, { password = it }, "密码", visualTransformation = PasswordVisualTransformation())
                            when (mode) {
                                "2fa" -> StudioField(secondary, { secondary = it.trim() }, "6 位动态码或恢复码")
                                "setup" -> StudioField(secondary, { secondary = it.trim() }, "Core 初始化凭据",
                                    visualTransformation = PasswordVisualTransformation())
                            }
                            Button({
                                request {
                                    val expected = CoreIdentity(inspectedId, inspectedKey)
                                    if (mode == "setup") graph.initialize(address, username, password, secondary, expected)
                                    else graph.login(address, username, password, if (mode == "2fa") secondary else "", expected)
                                    password = ""; secondary = ""
                                    onConnected()
                                }
                            }, Modifier.fillMaxWidth(), enabled = !busy && username.isNotBlank() && password.isNotBlank() &&
                                (mode == "password" || secondary.isNotBlank())) {
                                Text(if (busy) "正在验证…" else if (mode == "setup") "创建管理员并进入" else "连接并进入")
                            }
                            TextButton({ password = ""; secondary = ""; step = "offline" }, enabled = !busy) {
                                Text("网络受限 · 仅用本机离线音乐")
                            }
                        }
                    }
                }
                "offline" -> GlassPanel {
                    Icon(Icons.Rounded.CloudOff, null, tint = LocalMobileColors.current.warning)
                    Spacer(Modifier.height(10.dp))
                    Text("当前无法访问 Core", style = MaterialTheme.typography.titleLarge)
                    Text("首次使用时，连接 Core 后即可下载音乐供离线播放。")
                    TextButton({ back() }) { Text("重新连接 Core") }
                }
            }
            val error = problem.ifBlank { if (onExit == null) savedError else "" }
            if (error.isNotBlank()) Text(error, color = LocalMobileColors.current.danger)
        }
    }
}
