package dev.dickey.stereo.playback

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.ResolvingDataSource
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * The two streaming-quality settings (Wi-Fi, mobile) and the network check that picks between them. Synchronous on
 * purpose: the player's data source asks every time it opens a stream, so a queue started on Wi-Fi switches to the
 * mobile setting for the tracks that load after you leave. Downloads never go through here (they ask for raw).
 */
class StreamPolicy(private val context: Context) {
    private val prefs by lazy { context.getSharedPreferences("stream_quality", Context.MODE_PRIVATE) }
    private val cm by lazy { context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager }

    private val _version = MutableStateFlow(0)
    /** Bumped when a setting changes (the format line recomputes). */
    val version: StateFlow<Int> = _version

    var wifi: StreamQuality
        get() = StreamQuality.parse(prefs.getString(KEY_WIFI, null), StreamQuality.ORIGINAL)
        set(v) { prefs.edit().putString(KEY_WIFI, v.name).apply(); _version.value++ }

    var mobile: StreamQuality
        get() = StreamQuality.parse(prefs.getString(KEY_MOBILE, null), StreamQuality.NORMAL)
        set(v) { prefs.edit().putString(KEY_MOBILE, v.name).apply(); _version.value++ }

    /** The setting that applies on the current network. */
    fun current(): StreamQuality {
        val caps = runCatching { cm.getNetworkCapabilities(cm.activeNetwork) }.getOrNull()
        val cellular = caps?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true
        val metered = caps != null && !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        return NetworkChoice.quality(cellular, metered, wifi, mobile)
    }

    /** True when the phone has a connection that reaches the internet (a play from a download with none is "offline"). */
    fun online(): Boolean {
        val caps = runCatching { cm.getNetworkCapabilities(cm.activeNetwork) }.getOrNull() ?: return false
        return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
    }

    /** True on a metered or cellular network (the buffer only uses these when "Buffer on mobile data" is on). */
    fun metered(): Boolean {
        val caps = runCatching { cm.getNetworkCapabilities(cm.activeNetwork) }.getOrNull() ?: return false
        return caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
    }

    /** What each song's stream was actually opened as, newest last (the format line must not guess). */
    private val opened = object : LinkedHashMap<String, StreamUrls.Resolved>(16, 0.75f, false) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, StreamUrls.Resolved>?) = size > 16
    }

    fun record(r: StreamUrls.Resolved) { r.songId?.let { synchronized(opened) { opened.remove(it); opened[it] = r } } }
    fun openedAs(songId: String?): StreamUrls.Resolved? = songId?.let { synchronized(opened) { opened[it] } }

    /** The data source's rewrite: stream URLs get format/maxBitRate (and timeOffset after a seek) for the current network. */
    val resolver = ResolvingDataSource.Resolver { spec: DataSpec ->
        val uri = spec.uri.toString()
        if (StreamUrls.isStreamUrl(uri)) {
            val r = StreamUrls.resolve(uri, current())
            record(r)
            spec.buildUpon().setUri(android.net.Uri.parse(r.url)).setKey(r.cacheKey).build()
        } else spec
    }

    private companion object {
        const val KEY_WIFI = "wifi"
        const val KEY_MOBILE = "mobile"
    }
}

