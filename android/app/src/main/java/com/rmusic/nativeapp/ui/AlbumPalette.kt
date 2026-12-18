@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp.ui

import androidx.compose.runtime.*
import androidx.compose.ui.graphics.Color
import androidx.palette.graphics.Palette
import coil3.BitmapImage
import coil3.request.CachePolicy
import coil3.request.ImageRequest
import coil3.request.SuccessResult
import coil3.request.allowHardware
import com.rmusic.nativeapp.AppGraph
import com.rmusic.nativeapp.artworkCacheKey
import com.rmusic.nativeapp.artworkMemoryKey
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal data class AlbumTones(val first: Color, val second: Color)

@Composable
internal fun albumTones(graph: AppGraph, cover: String, fallback: AlbumTones): AlbumTones {
    val api = graph.api.value
    val namespace = api?.session?.cacheNamespace.orEmpty()
    val url = api?.image(cover)
    val offline = graph.runtime.selectedZone.value == "offline"
    val tones by produceState(fallback, url, namespace, offline, fallback) {
        if (url == null) {
            value = fallback
            return@produceState
        }
        value = withContext(Dispatchers.IO) {
            val result = graph.images.execute(
                ImageRequest.Builder(graph.application)
                    .data(url)
                    .networkCachePolicy(if (offline) CachePolicy.DISABLED else CachePolicy.ENABLED)
                    .memoryCacheKey(artworkMemoryKey(namespace, url) + ":palette")
                    .diskCacheKey(artworkCacheKey(namespace, url))
                    .size(96)
                    .allowHardware(false)
                    .build()
            )
            val bitmap = ((result as? SuccessResult)?.image as? BitmapImage)?.bitmap
                ?: return@withContext fallback
            val palette = Palette.from(bitmap).maximumColorCount(8).generate()
            val first = palette.mutedSwatch ?: palette.dominantSwatch ?: return@withContext fallback
            val second = listOfNotNull(palette.darkMutedSwatch, palette.lightVibrantSwatch,
                palette.vibrantSwatch, palette.lightMutedSwatch, palette.dominantSwatch)
                .firstOrNull { it.rgb != first.rgb }
            AlbumTones(Color(first.rgb), second?.let { Color(it.rgb) } ?: fallback.second)
        }
    }
    return tones
}
