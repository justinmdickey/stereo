package dev.dickey.stereo.playback

import android.content.Context

/**
 * The pure rules of the queue buffer ("Buffer ahead"): which upcoming songs to fetch, what they are stored under and
 * whether the network allows it. No Android types, so all of it is unit-tested on the JVM. The cache itself is
 * [QueueBufferCache]; the loop that drives it is [QueuePrefetcher].
 */
object QueueBuffer {
    /** The choices in Settings (0 = Off) and the default. */
    val CHOICES = listOf(0, 3, 5, 10)
    const val DEFAULT_COUNT = 5

    /** Bounded: the least recently used songs go first when the buffer is over this. Downloads live elsewhere and are never touched. */
    const val MAX_BYTES = 512L * 1024 * 1024

    private const val TRANSCODED_TAG = "|opus|"

    fun label(count: Int): String = if (count <= 0) "Off" else "$count songs"

    /**
     * The stored key of a stream: the song plus what is actually played (raw file, or Opus at a rate), so a change of
     * quality or network never serves the wrong bytes. A transcoded stream that starts part-way (after a seek) is
     * never cached: its bytes are only a tail.
     */
    fun key(songId: String?, transcoded: Boolean, quality: StreamQuality, offsetSeconds: Int): String? {
        if (songId.isNullOrEmpty()) return null
        if (!transcoded) return "$songId|raw"
        if (offsetSeconds > 0) return null
        return "$songId$TRANSCODED_TAG${quality.kbps}"
    }

    /**
     * Navidrome ignores Range on a transcoded stream, so half of one cannot be continued: such a key may be read from
     * the cache only once the whole stream is there. A raw file supports ranges and can always be read through the cache.
     */
    fun isTranscodedKey(key: String): Boolean = key.contains(TRANSCODED_TAG)

    fun useCache(key: String?, complete: (String) -> Boolean): Boolean =
        key != null && (!isTranscodedKey(key) || complete(key))

    /**
     * Window indices of the next [count] songs in play order, never the current one, never twice. [next] is the
     * player's own "next window" (it knows shuffle and repeat); it returns a negative number at the end of the queue.
     */
    fun upcoming(current: Int, count: Int, next: (Int) -> Int): List<Int> {
        if (count <= 0 || current < 0) return emptyList()
        val out = ArrayList<Int>()
        val seen = HashSet<Int>().apply { add(current) }
        var i = next(current)
        while (i >= 0 && out.size < count && seen.add(i)) { out.add(i); i = next(i) }
        return out
    }

    /** Setting "Buffer on mobile data" is off: only an unmetered network (Wi-Fi, Ethernet) may be used. */
    fun networkAllowed(online: Boolean, metered: Boolean, mobileData: Boolean): Boolean = online && (mobileData || !metered)
}

/** The two settings. Plain SharedPreferences, like the streaming-quality ones (the player service reads them synchronously). */
class BufferPrefs(context: Context) {
    private val prefs = context.getSharedPreferences("queue_buffer", Context.MODE_PRIVATE)

    private val _version = kotlinx.coroutines.flow.MutableStateFlow(0)
    /** Bumped when a setting changes. */
    val version: kotlinx.coroutines.flow.StateFlow<Int> = _version

    /** Songs to keep fetched ahead; 0 = Off. */
    var count: Int
        get() = prefs.getInt(KEY_COUNT, QueueBuffer.DEFAULT_COUNT).takeIf { it in QueueBuffer.CHOICES } ?: QueueBuffer.DEFAULT_COUNT
        set(v) { prefs.edit().putInt(KEY_COUNT, v).apply(); _version.value++ }

    /** Default off: the buffer uses Wi-Fi only, like downloads. */
    var mobileData: Boolean
        get() = prefs.getBoolean(KEY_MOBILE, false)
        set(v) { prefs.edit().putBoolean(KEY_MOBILE, v).apply(); _version.value++ }

    private companion object {
        const val KEY_COUNT = "count"
        const val KEY_MOBILE = "mobile_data"
    }
}
