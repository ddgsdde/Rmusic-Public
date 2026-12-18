package com.rmusic.nativeapp.ui

import android.os.Build
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import com.rmusic.core.Track
import java.util.Locale

internal val LocalDockInset = compositionLocalOf { 0.dp }

@Composable
internal fun dockContentPadding() = PaddingValues(start = 20.dp, top = 20.dp, end = 20.dp, bottom = 20.dp + LocalDockInset.current)

@Composable
internal fun MobileAppBar(title: String, onBack: (() -> Unit)? = null, actions: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.fillMaxWidth().height(50.dp).padding(horizontal = 20.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        onBack?.let { MobileIcon(MobileIcons.Back, "返回", soft = true, onClick = it) }
        Text(title, Modifier.weight(1f), style = MaterialTheme.typography.titleLarge,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
        actions()
    }
}

@Composable
internal fun MobileIcon(
    icon: ImageVector, label: String, modifier: Modifier = Modifier, soft: Boolean = false,
    size: Int = 36, iconSize: Int = 18, enabled: Boolean = true, accent: Boolean = false,
    primary: Boolean = false, inverse: Boolean = false, tintOverride: Color? = null, onClick: () -> Unit,
) {
    val c = LocalMobileColors.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed && !LocalReducedMotion.current) .94f else 1f,
        tween(125, easing = MobileEase), label = "press")
    Box(modifier.size(size.dp).graphicsLayer { scaleX = scale; scaleY = scale }.clip(CircleShape)
        .background(if (inverse) c.text else if (primary) c.accent else if (soft) c.pill else Color.Transparent)
        .clickable(enabled = enabled, role = androidx.compose.ui.semantics.Role.Button,
            interactionSource = source, indication = null, onClick = onClick),
        contentAlignment = Alignment.Center) {
        val tint = tintOverride ?: if (inverse) c.background else if (primary) Color.White else if (accent) c.accent else c.secondary
        Icon(icon, label, Modifier.size(iconSize.dp), tint.copy(alpha = if (enabled) 1f else .43f))
    }
}

@Composable
internal fun CoreGlyph(modifier: Modifier = Modifier, tint: Color = LocalMobileColors.current.accent) {
    Canvas(modifier.size(20.dp)) {
        for (fraction in listOf(.42f, .29f, .16f))
            drawCircle(tint, size.minDimension * fraction, style = Stroke(1.3.dp.toPx(), cap = StrokeCap.Round))
    }
}

@Composable
internal fun CorePill(online: Boolean, action: () -> Unit) {
    val c = LocalMobileColors.current
    Row(Modifier.height(34.dp).clip(PillShape).background(c.pill).clickable(onClick = action)
        .padding(horizontal = 11.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.size(7.dp).background(if (online) c.success else c.warning, CircleShape))
        Text("Core", fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
internal fun MobileRow(
    title: String, detail: String = "", icon: ImageVector? = null,
    onClick: () -> Unit,
) {
    val c = LocalMobileColors.current
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable(onClick = onClick).padding(vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(11.dp)) {
        icon?.let {
            Box(Modifier.size(34.dp).background(c.pill, RoundedCornerShape(10.dp)), contentAlignment = Alignment.Center) {
                Icon(it, null, Modifier.size(18.dp), c.secondary)
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (detail.isNotBlank()) Text(detail, style = MaterialTheme.typography.bodySmall, color = c.secondary,
                maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        Icon(MobileIcons.ChevR, null, Modifier.size(16.dp), c.muted)
    }
}

@Composable
internal fun ConnectionBanner(message: String, retry: () -> Unit, offline: () -> Unit) {
    val c = LocalMobileColors.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 3.dp)
        .clip(RoundedCornerShape(12.dp)).background(c.warning.copy(alpha = .12f)).padding(start = 10.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Icon(Icons.Rounded.CloudOff, null, Modifier.size(16.dp), c.warning)
        Text(message, Modifier.weight(1f).padding(start = 7.dp), color = c.warning,
            style = MaterialTheme.typography.labelSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
        TextButton(retry, contentPadding = PaddingValues(horizontal = 7.dp)) { Text("重连") }
        TextButton(offline, contentPadding = PaddingValues(horizontal = 7.dp)) { Text("离线") }
    }
}

@Composable
internal fun MobileSheet(title: String, close: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val reduced = LocalReducedMotion.current
    val visibility = remember { MutableTransitionState(false).apply { targetState = true } }
    val dismiss = { visibility.targetState = false }
    LaunchedEffect(visibility.targetState, visibility.currentState, visibility.isIdle) {
        if (visibility.isIdle && !visibility.targetState) close()
    }
    val colors = LocalMobileColors.current
    val height = LocalConfiguration.current.screenHeightDp.dp * .78f
    Dialog(dismiss, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        val window = (LocalView.current.parent as DialogWindowProvider).window
        SideEffect { window.setDimAmount(0f) }
        val shade by animateFloatAsState(if (visibility.targetState) .44f else 0f,
            tween(if (reduced) 0 else 220), label = "sheet shade")
        val scrimInteraction = remember { MutableInteractionSource() }
        Column(Modifier.fillMaxSize().drawBehind { drawRect(Color.Black.copy(alpha = shade)) }.imePadding()) {
            Spacer(Modifier.weight(1f).fillMaxWidth()
                .clickable(interactionSource = scrimInteraction, indication = null, onClick = dismiss))
            AnimatedVisibility(
                visibility,
                enter = slideInVertically(tween(if (reduced) 0 else 340, easing = MobileEase)) { it },
                exit = slideOutVertically(tween(if (reduced) 0 else 260, easing = MobileEase)) { it },
                label = "sheet",
            ) {
                Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp))
                    .background(colors.raised).navigationBarsPadding().heightIn(max = height)
                    .semantics { paneTitle = title }) {
                    Box(Modifier.padding(top = 10.dp, bottom = 6.dp).size(38.dp, 4.dp)
                        .align(Alignment.CenterHorizontally).background(colors.line, PillShape))
                    Row(Modifier.fillMaxWidth().padding(start = 20.dp, top = 6.dp, end = 20.dp, bottom = 12.dp),
                        verticalAlignment = Alignment.CenterVertically) {
                        Text(title, Modifier.weight(1f), style = display(26, 32))
                        MobileIcon(Icons.Rounded.Close, "关闭", soft = true, onClick = dismiss)
                    }
                    HorizontalDivider(color = colors.line)
                    Column(Modifier.fillMaxWidth().weight(1f, fill = false).verticalScroll(rememberScrollState())
                        .padding(start = 20.dp, top = 14.dp, end = 20.dp, bottom = 24.dp), content = content)
                }
            }
        }
    }
}

internal fun Track.specification(compact: Boolean = true): String {
    val hz = if (rate > 0) String.format(Locale.ROOT, if (rate % 1000 == 0) "%.0f" else "%.1f", rate / 1000.0) + " kHz" else ""
    return listOf(format.takeUnless { it == "unknown" }?.uppercase().orEmpty(),
        if (!compact && bits > 0) "$bits bit" else "", hz).filter(String::isNotBlank).joinToString(" · ")
}
