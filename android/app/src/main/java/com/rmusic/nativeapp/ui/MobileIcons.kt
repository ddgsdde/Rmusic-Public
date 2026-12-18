package com.rmusic.nativeapp.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.dp

internal object MobileIcons {
    private data class Shape(val data: String, val filled: Boolean = false, val width: Float = 1.8f)

    private fun glyph(name: String, vararg shapes: Shape): ImageVector =
        ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f).apply {
            for (shape in shapes) {
                addPath(
                    pathData = PathParser().parsePathString(shape.data).toNodes(),
                    fill = if (shape.filled) SolidColor(Color.Black) else null,
                    stroke = if (shape.filled) null else SolidColor(Color.Black),
                    strokeLineWidth = shape.width,
                    strokeLineCap = StrokeCap.Round,
                    strokeLineJoin = StrokeJoin.Round,
                )
            }
        }.build()

    val Home by lazy {
        glyph("home", Shape("M3 10.5L12 3l9 7.5V20a1 1 0 0 1-1 1h-5.5v-6.5h-5V21H4a1 1 0 0 1-1-1z"))
    }
    val Compass by lazy {
        glyph("compass", Shape("M3 12 a9 9 0 1 0 18 0 a9 9 0 1 0 -18 0z"),
            Shape("M15.5 8.5 L13.5 13.5 L8.5 15.5 L10.5 10.5 L15.5 8.5z"))
    }
    val Library by lazy {
        glyph("library", Shape("M4 19.5A2.5 2.5 0 0 1 6.5 17H20"),
            Shape("M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z"))
    }
    val Playlists by lazy {
        glyph("playlists", Shape("M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01"))
    }
    val User by lazy {
        glyph("user", Shape("M8 8 a4 4 0 1 0 8 0 a4 4 0 1 0 -8 0z"),
            Shape("M5 20a7 7 0 0 1 14 0"))
    }
    val Search by lazy {
        glyph("search", Shape("M4 11 a7 7 0 1 0 14 0 a7 7 0 1 0 -14 0z"),
            Shape("m20 20-3.5-3.5"))
    }
    val Back by lazy {
        glyph("back", Shape("M15 18l-6-6 6-6"))
    }
    val Down by lazy {
        glyph("down", Shape("M6 9l6 6 6-6"))
    }
    val ChevR by lazy {
        glyph("chevR", Shape("M9 18l6-6-6-6"))
    }
    val Play by lazy {
        glyph("play", Shape("M6 4 L20 12 L6 20 L6 4z", filled = true))
    }
    val Pause by lazy {
        glyph("pause", Shape("M7.2 4h1.6q1.2 0 1.2 1.2v13.6q0 1.2 -1.2 1.2h-1.6q-1.2 0 -1.2 -1.2v-13.6q0 -1.2 1.2 -1.2z", filled = true),
            Shape("M15.2 4h1.6q1.2 0 1.2 1.2v13.6q0 1.2 -1.2 1.2h-1.6q-1.2 0 -1.2 -1.2v-13.6q0 -1.2 1.2 -1.2z", filled = true))
    }
    val Prev by lazy {
        glyph("prev", Shape("M19 20 L9 12 L19 4 L19 20z", filled = true),
            Shape("M5 5L5 19", width = 2f))
    }
    val Next by lazy {
        glyph("next", Shape("M5 4 L15 12 L5 20 L5 4z", filled = true),
            Shape("M19 5L19 19", width = 2f))
    }
    val Heart by lazy {
        glyph("heart", Shape("M12 20.5s-7.5-4.7-9.2-9.2C1.6 8 3.8 4.5 7.4 4.5c2 0 3.7 1.1 4.6 2.7.9-1.6 2.6-2.7 4.6-2.7 3.6 0 5.8 3.5 4.6 6.8-1.7 4.5-9.2 9.2-9.2 9.2z"))
    }
    val HeartFill by lazy {
        glyph("heartFill", Shape("M12 20.5s-7.5-4.7-9.2-9.2C1.6 8 3.8 4.5 7.4 4.5c2 0 3.7 1.1 4.6 2.7.9-1.6 2.6-2.7 4.6-2.7 3.6 0 5.8 3.5 4.6 6.8-1.7 4.5-9.2 9.2-9.2 9.2z", filled = true))
    }
    val More by lazy {
        glyph("more", Shape("M3.6 12 a1.4 1.4 0 1 0 2.8 0 a1.4 1.4 0 1 0 -2.8 0z", filled = true),
            Shape("M10.6 12 a1.4 1.4 0 1 0 2.8 0 a1.4 1.4 0 1 0 -2.8 0z", filled = true),
            Shape("M17.6 12 a1.4 1.4 0 1 0 2.8 0 a1.4 1.4 0 1 0 -2.8 0z", filled = true))
    }
    val Queue by lazy {
        glyph("queue", Shape("M3 6h14M3 12h10M3 18h10M17 15l4 2.5-4 2.5v-5z"))
    }
    val Shuffle by lazy {
        glyph("shuffle", Shape("M16 3h5v5M4 20L21 3M21 16v5h-5M15 15l6 6M4 4l5 5"))
    }
    val Repeat by lazy {
        glyph("repeat", Shape("M17 2l4 4-4 4"),
            Shape("M3 11V9a4 4 0 0 1 4-4h14"),
            Shape("M7 22l-4-4 4-4"),
            Shape("M21 13v2a4 4 0 0 1-4 4H3"))
    }
    val Speaker by lazy {
        glyph("speaker", Shape("M8 2h8q3 0 3 3v14q0 3 -3 3h-8q-3 0 -3 -3v-14q0 -3 3 -3z"),
            Shape("M8.5 14 a3.5 3.5 0 1 0 7 0 a3.5 3.5 0 1 0 -7 0z"),
            Shape("M11 6.5 a1 1 0 1 0 2 0 a1 1 0 1 0 -2 0z", filled = true))
    }
    val Moon by lazy {
        glyph("moon", Shape("M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"))
    }
    val Cast by lazy {
        glyph("cast", Shape("M2 16.1A5 5 0 0 1 5.9 20M2 12.05A9 9 0 0 1 9.95 20M2 8V6a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-6"))
    }
    val Wave by lazy {
        glyph("wave", Shape("M3 12h2.5l2-6 3.5 12 3-9 2 3H21"))
    }
    val Info by lazy {
        glyph("info", Shape("M3 12 a9 9 0 1 0 18 0 a9 9 0 1 0 -18 0z"),
            Shape("M12 11L12 16"),
            Shape("M11.2 7.5 a0.8 0.8 0 1 0 1.6 0 a0.8 0.8 0 1 0 -1.6 0z", filled = true))
    }
}
