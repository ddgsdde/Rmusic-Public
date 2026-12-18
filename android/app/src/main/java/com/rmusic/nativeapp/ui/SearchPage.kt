@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp.ui

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import com.rmusic.core.*
import com.rmusic.nativeapp.AppGraph
import kotlinx.coroutines.*
import org.json.JSONObject

@Composable
fun SearchPage(graph: AppGraph, a: Actions, query: String, initialSource: String = "") {
    var input by rememberSaveable(query) { mutableStateOf(query) }
    var source by rememberSaveable(initialSource) { mutableStateOf(initialSource.ifBlank { "all" }) }
    var recent by remember { mutableStateOf(graph.preferences.recentSearches) }
    val plugins = rememberPage(graph, "plugins")
    val available = remember(plugins.value) {
        plugins.value.connectedMusicSources().map { it.text("id") to it.text("name") }
    }
    val api = graph.api.value
    var result by remember { mutableStateOf(emptyList<JSONObject>()) }
    var error by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val trimmed = input.trim()
    LaunchedEffect(api, trimmed, source, available) {
        result = emptyList()
        error = ""
        busy = false
        if (trimmed.isEmpty() || api == null) return@LaunchedEffect
        busy = true
        try {
            delay(320)
            val encoded = pathId(trimmed)
            val paths = buildList {
                if (source in setOf("all", "local")) add("library/search?q=$encoded&limit=40&storage=owned")
                for ((id, _) in available) if (source == "all" || source == id)
                    add("providers/${pathId(id)}/search?q=$encoded&limit=20")
            }
            if (paths.isEmpty()) {
                error = "此音源尚未启用"
                return@LaunchedEffect
            }
            supervisorScope {
                val pages = paths.map { path ->
                    async {
                        try { Result.success(api.request(path).rows()) }
                        catch (e: CancellationException) { throw e }
                        catch (e: Exception) { Result.failure(e) }
                    }
                }.awaitAll()
                result = pages.flatMap { it.getOrDefault(emptyList()) }.distinctBy { it.text("id") }
                error = pages.firstOrNull { it.isFailure }?.exceptionOrNull()?.message.orEmpty()
            }
        } finally { busy = false }
    }
    fun submit() {
        if (trimmed.isNotEmpty()) {
            recent = (listOf(trimmed) + recent.filterNot { it == trimmed }).take(8)
            graph.preferences.recentSearches = recent
        }
    }
    Column(Modifier.fillMaxSize()) {
        SearchBarRow(input, { input = it }, ::submit)
        StudioTabs(source, listOf("all" to "全部音源", "local" to "本地") + available,
            change = { source = it }, modifier = Modifier.padding(horizontal = 20.dp))
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (trimmed.isEmpty()) {
                if (recent.isNotEmpty()) item {
                    Section("最近搜索")
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(recent) { word -> PillAction(word) { input = word } }
                    }
                }
                item {
                    Section("浏览分类")
                    val categories = listOf("华语流行", "摇滚", "爵士", "古典", "电子", "原声")
                    for ((i, pair) in categories.chunked(2).withIndex()) {
                        Row(Modifier.fillMaxWidth().padding(vertical = 5.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            pair.forEachIndexed { j, label ->
                                val colors = listOf(Color(0xff98654e), Color(0xff675d7f), Color(0xff4b7676),
                                    Color(0xff766c58), Color(0xff556786), Color(0xff846069))
                                Box(Modifier.weight(1f).height(74.dp).clip(MaterialTheme.shapes.medium)
                                    .background(Brush.linearGradient(listOf(colors[i * 2 + j], colors[i * 2 + j].copy(alpha = .75f))))
                                    .clickable { input = label }.padding(12.dp), contentAlignment = Alignment.BottomStart) {
                                    Text(label, style = MaterialTheme.typography.titleMedium, color = Color.White)
                                }
                            }
                        }
                    }
                }
            } else {
                if (busy) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
                if (error.isNotBlank()) item { Notice(error) }
                if (!busy && error.isBlank() && result.isEmpty()) item { Notice("没有匹配的曲目") }
                itemsIndexed(result, key = { i, row -> "${row.text("id")}:$i" }) { i, row ->
                    TrackRow(graph, Track(row), a, { submit(); a.play(result, i) })
                }
            }
        }
    }
}
