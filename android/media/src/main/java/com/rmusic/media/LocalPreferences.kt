package com.rmusic.media

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONObject

class LocalPreferences(context: Context) {
    companion object {
        const val GiB = 1024L * 1024L * 1024L
        private val themes = setOf("system", "light", "dark")
        val homeDefaults = listOf("daily", "albums", "tracks", "artists")
    }

    private val disk = context.getSharedPreferences("native-settings", Context.MODE_PRIVATE)
    private val mutable = MutableStateFlow(read())
    val policy = mutable.asStateFlow()
    var musicBytes: Long
        get() = disk.getLong("musicBytes", 2L * GiB).coerceIn(GiB, 16L * GiB)
        set(v) {
            require(v in GiB..16L * GiB)
            disk.edit().putLong("musicBytes", v).apply()
        }

    var theme: String
        get() = disk.getString("theme", null)?.takeIf { it in themes } ?: "system"
        set(value) {
            require(value in themes)
            disk.edit().putString("theme", value).apply()
        }

    var reducedMotion: Boolean
        get() = disk.getBoolean("reducedMotion", false)
        set(value) { disk.edit().putBoolean("reducedMotion", value).apply() }

    var homeSections: List<String>
        get() = disk.getString("homeSections", null)?.split(',')?.filter { it in homeDefaults || it == "recent" }
            ?: homeDefaults
        set(value) { disk.edit().putString("homeSections", value.distinct().joinToString(",")).apply() }

    var recentSearches: List<String>
        get() = runCatching {
            val data = org.json.JSONArray(disk.getString("recentSearches", "[]"))
            List(data.length()) { data.getString(it) }
        }.getOrDefault(emptyList())
        set(value) { disk.edit().putString("recentSearches", org.json.JSONArray(value.take(8)).toString()).apply() }

    var lyricRomanization: Boolean
        get() = disk.getBoolean("lyricRomanization", false)
        set(value) { disk.edit().putBoolean("lyricRomanization", value).apply() }

    var lyricSize: Int
        get() = disk.getInt("lyricSize", 21).coerceIn(16, 30)
        set(value) { disk.edit().putInt("lyricSize", value.coerceIn(16, 30)).apply() }

    var rawPcmCompatibility: Boolean
        get() = disk.getBoolean("rawPcm-" + android.os.Build.FINGERPRINT, false)
        set(value) {
            disk.edit().putBoolean("rawPcm-" + android.os.Build.FINGERPRINT, value).apply()
        }

    var resumeDownloads: Boolean
        get() = disk.getBoolean("resumeDownloads", true)
        set(value) {
            disk.edit().putBoolean("resumeDownloads", value).apply()
        }

    var mixWithOtherApps: Boolean
        get() = disk.getBoolean("mixWithOtherApps", false)
        set(value) { disk.edit().putBoolean("mixWithOtherApps", value).apply() }

    var backgroundControl: Boolean
        get() = disk.getBoolean("backgroundControl", false)
        set(value) {
            disk.edit().putBoolean("backgroundControl", value).apply()
        }

    var translate: Boolean
        get() = disk.getBoolean("translation", true)
        set(v) {
            disk.edit().putBoolean("translation", v).apply()
        }

    var vinylPlayer: Boolean
        get() = disk.getBoolean("vinylPlayer", false)
        set(value) {
            disk.edit().putBoolean("vinylPlayer", value).apply()
        }

    fun lastPlaybackZone(namespace: String): String? = disk.getString("playbackZone-$namespace", null)

    fun rememberPlaybackZone(namespace: String, id: String?) {
        disk.edit().putString("playbackZone-$namespace", id).apply()
    }

    var lyricOffset: Int
        get() = disk.getInt("lyricOffset", 0)
        set(v) {
            disk.edit().putInt("lyricOffset", v.coerceIn(-5000, 5000)).apply()
        }

    var clientName: String
        get() = disk.getString("clientName", android.os.Build.MODEL)!!
        set(v) {
            require(v.isNotBlank() && v.length <= 80)
            disk.edit().putString("clientName", v).apply()
        }

    val endpointId: String
        get() =
            disk.getString("endpointId", null)
                ?: ("android-native-" + java.util.UUID.randomUUID()).also {
                    disk.edit().putString("endpointId", it).commit()
                }

    fun save(value: ListeningPolicy) {
        require(value.bufferSeconds in 5..60)
        disk
            .edit()
            .putString(
                "policy",
                JSONObject()
                    .put("opus", value.mobileOpus)
                    .put("kbps", value.opusKbps)
                    .put("mobileRate", value.mobileMaxRate)
                    .put("mobileBits", value.mobileMaxBits)
                    .put("wifiRate", value.wifiMaxRate)
                    .put("wifiBits", value.wifiMaxBits)
                    .put("buffer", value.bufferSeconds)
                    .put("output", value.outputMode.name)
                    .put("device", value.deviceId)
                    .put("network", value.networkMode)
                    .toString(),
            )
            .apply()
        mutable.value = value
    }

    private fun read() = runCatching {
        val v = JSONObject(disk.getString("policy", "{}")!!)
        ListeningPolicy(
            v.optBoolean("opus"),
            v.optInt("kbps", 160),
            v.optInt("mobileRate", 96000),
            v.optInt("mobileBits", 24),
            v.optInt("wifiRate", 192000),
            v.optInt("wifiBits", 24),
            v.optInt("buffer", 15),
            OutputMode.valueOf(v.optString("output", "AUTO")),
            v.optInt("device"),
            v.optString("network", "auto"),
        )
    }
        .getOrDefault(ListeningPolicy())
}
