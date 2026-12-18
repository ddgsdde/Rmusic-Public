package com.rmusic.nativeapp.ui

import androidx.activity.compose.LocalActivity
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat

internal val MobileEase = CubicBezierEasing(.22f, 1f, .36f, 1f)
internal val LocalReducedMotion = compositionLocalOf { false }
internal val GlassShape = RoundedCornerShape(22.dp)
internal val PillShape = RoundedCornerShape(999.dp)

internal data class MobileColors(
    val background: Color,
    val raised: Color,
    val subtle: Color,
    val glass: Color,
    val pill: Color,
    val line: Color,
    val text: Color,
    val secondary: Color,
    val muted: Color,
    val accent: Color,
    val accentSoft: Color,
    val success: Color,
    val warning: Color,
    val danger: Color,
    val dark: Boolean = false,
)

private val silk = MobileColors(
    Color(0xfff6f4ef), Color.White, Color(0xffedeae2), Color(0xfffaf8f3).copy(alpha = .80f),
    Color(0xff181614).copy(alpha = .055f), Color(0xff181614).copy(alpha = .075f),
    Color(0xff181614), Color(0xff57524c), Color(0xff8d867e), Color(0xffc24922),
    Color(0xffc24922).copy(alpha = .11f), Color(0xff1f7a4d), Color(0xffb26a12), Color(0xffc5392f),
)
private val obsidian = MobileColors(
    Color(0xff11100f), Color(0xff1b1917), Color(0xff24211e), Color(0xff191715).copy(alpha = .80f),
    Color(0xfffff8f0).copy(alpha = .075f), Color(0xfffff8f0).copy(alpha = .075f),
    Color(0xfff4efe8), Color(0xffaca59b), Color(0xff706a62), Color(0xffe2653e),
    Color(0xffe2653e).copy(alpha = .16f), Color(0xff4db882), Color(0xffe5a046), Color(0xffea665b), true,
)
internal val LocalMobileColors = staticCompositionLocalOf { silk }

@Composable
internal fun MobileTheme(mode: String, reducedMotion: Boolean, content: @Composable () -> Unit) {
    val dark = mode == "dark" || mode != "light" && isSystemInDarkTheme()
    val window = LocalActivity.current?.window
    SideEffect {
        window?.let {
            val systemBars = WindowCompat.getInsetsController(it, it.decorView)
            systemBars.isAppearanceLightStatusBars = !dark
            systemBars.isAppearanceLightNavigationBars = !dark
        }
    }
    val c = if (dark) obsidian else silk
    val base = if (dark) darkColorScheme() else lightColorScheme()
    val scheme = base.copy(
        primary = c.accent, onPrimary = Color.White, primaryContainer = c.accentSoft,
        onPrimaryContainer = c.accent, secondary = c.accent, onSecondary = Color.White,
        secondaryContainer = c.accentSoft, onSecondaryContainer = c.accent,
        background = c.background, onBackground = c.text, surface = c.raised, onSurface = c.text,
        surfaceVariant = c.subtle, onSurfaceVariant = c.secondary, outline = c.muted,
        outlineVariant = c.line, surfaceTint = Color.Transparent, surfaceDim = c.background,
        surfaceBright = c.raised, surfaceContainerLowest = c.background, surfaceContainerLow = c.background,
        surfaceContainer = c.raised, surfaceContainerHigh = c.raised, surfaceContainerHighest = c.subtle,
        error = c.danger, errorContainer = c.danger.copy(alpha = .13f), onErrorContainer = c.text,
    )
    CompositionLocalProvider(LocalMobileColors provides c, LocalReducedMotion provides reducedMotion) {
        MaterialTheme(
            colorScheme = scheme,
            shapes = Shapes(
                extraSmall = RoundedCornerShape(9.dp), small = RoundedCornerShape(12.dp),
                medium = RoundedCornerShape(16.dp), large = GlassShape, extraLarge = GlassShape,
            ),
            typography = Typography(
                headlineLarge = display(30, 36), headlineMedium = display(26, 32),
                headlineSmall = display(24, 29),
                titleLarge = type(19, 24, FontWeight.SemiBold), titleMedium = type(15, 21, FontWeight.SemiBold),
                bodyLarge = type(15, 22), bodyMedium = type(14, 20), bodySmall = type(12, 17),
                labelLarge = type(13, 18, FontWeight.Medium), labelMedium = type(12, 16),
                labelSmall = type(11, 15),
            ),
            content = content,
        )
    }
}

private fun type(size: Int, line: Int, weight: FontWeight = FontWeight.Normal) =
    TextStyle(fontSize = size.sp, lineHeight = line.sp, fontWeight = weight)

internal fun display(size: Int, line: Int) =
    type(size, line, FontWeight.SemiBold).copy(fontFamily = FontFamily.Serif)
internal val Tabular = TextStyle(fontFeatureSettings = "'tnum'")

@Composable
fun GlassPanel(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val colors = LocalMobileColors.current
    Column(modifier.fillMaxWidth().background(colors.raised, GlassShape)
        .border(1.dp, colors.line, GlassShape).padding(16.dp), content = content)
}

fun duration(seconds: Double): String {
    val total = if (seconds.isFinite()) seconds.coerceAtLeast(0.0).toLong() else 0L
    return "${total / 60}:${(total % 60).toString().padStart(2, '0')}"
}
