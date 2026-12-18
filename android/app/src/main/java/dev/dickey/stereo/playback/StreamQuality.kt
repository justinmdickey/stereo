package dev.dickey.stereo.playback

import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.util.Locale

/**
 * Streaming quality (shared decision with the Linux app, see docs/design.md): Original asks the server for the raw
 * file, the others ask Navidrome to transcode to Opus at that bit rate. [kbps] is null for Original.
 */
enum class StreamQuality(val label: String, val kbps: Int?) {
    ORIGINAL("Original", null),
    HIGH("High", 192),
    NORMAL("Normal", 128),
    LOW("Low", 64),
    ;

    /** "Original (lossless)" / "High (Opus 192 kbps)", for the settings rows. */
    val description: String get() = if (kbps == null) "Original (no transcoding)" else "$label (Opus $kbps kbps)"

    companion object {
        fun parse(name: String?, default: StreamQuality): StreamQuality = entries.firstOrNull { it.name == name } ?: default
    }
}

/** What a stream request will actually be, given the song and the chosen quality. */
data class StreamPlan(val transcode: Boolean, val quality: StreamQuality)

/**
 * Pure rules for building stream URLs. The stream URL the queue holds is the plain `/rest/stream?id=...` one; the
 * player's data source rewrites it at load time with [resolve], so the quality follows the network at that moment.
 * Per-song facts the rewrite needs travel in the URL fragment ("#src=flac,871&off=120"), which is never sent to the
 * server and is stripped by [resolve].
 */
object StreamUrls {
    private val LOSSLESS = setOf("flac", "wav", "wave", "alac", "aiff", "aif", "ape", "wv", "dsf", "dff", "tta", "shn")
    const val FORMAT = "opus"

    /** Transcode only when it saves bandwidth: lossless sources always, lossy ones only above the target rate. */
    fun plan(suffix: String?, bitRateKbps: Int?, quality: StreamQuality): StreamPlan {
        val target = quality.kbps ?: return StreamPlan(false, quality)
        val sfx = suffix?.lowercase(Locale.ROOT).orEmpty()
        val transcode = when {
            sfx in LOSSLESS -> true
            bitRateKbps != null && bitRateKbps > target -> true
            else -> false // lossy and already small (or unknown): re-encoding would only add loss
        }
        return StreamPlan(transcode, quality)
    }

    /** Adds the per-song facts as a fragment, for the data source to read back. */
    fun withHints(url: String, suffix: String?, bitRateKbps: Int?): String {
        if (suffix.isNullOrBlank() && bitRateKbps == null) return url
        return "$url#src=${suffix.orEmpty().lowercase(Locale.ROOT)},${bitRateKbps ?: 0}"
    }

    /** The same URL asking the server to start [seconds] into a transcoded stream. */
    fun withOffset(url: String, seconds: Int): String {
        val base = url.substringBefore('#')
        val frag = url.substringAfter('#', "")
        val kept = frag.split('&').filter { it.isNotEmpty() && !it.startsWith("off=") }
        val parts = if (seconds > 0) kept + "off=$seconds" else kept
        return if (parts.isEmpty()) base else base + "#" + parts.joinToString("&")
    }

    /** Seconds into the stream the URL was asked to start at (0 when none). */
    fun offsetSeconds(url: String): Int =
        fragmentParam(url, "off")?.toIntOrNull()?.coerceAtLeast(0) ?: 0

    private fun fragmentParam(url: String, key: String): String? =
        url.substringAfter('#', "").split('&').firstOrNull { it.startsWith("$key=") }?.substringAfter('=')

    data class Resolved(
        val url: String, val songId: String?, val transcoded: Boolean, val quality: StreamQuality,
        /** What the queue buffer stores this stream under (see [QueueBuffer.key]); null = never cached. */
        val cacheKey: String? = null,
    )

    /**
     * The final URL for [url] (a `/rest/stream` URL with hints) under [quality]. A URL that already names a
     * `format` (downloads ask for raw) is left alone apart from dropping the fragment.
     */
    fun resolve(url: String, quality: StreamQuality): Resolved {
        val base = url.substringBefore('#')
        val http: HttpUrl = base.toHttpUrlOrNull() ?: return Resolved(base, null, false, quality)
        val songId = http.queryParameter("id")
        if (http.queryParameter("format") != null) return Resolved(base, songId, http.queryParameter("format") != "raw", quality)
        val hint = fragmentParam(url, "src")?.split(',')
        val plan = plan(hint?.getOrNull(0), hint?.getOrNull(1)?.toIntOrNull()?.takeIf { it > 0 }, quality)
        val b = http.newBuilder()
        if (plan.transcode) {
            b.addQueryParameter("format", FORMAT).addQueryParameter("maxBitRate", quality.kbps.toString())
            val off = offsetSeconds(url)
            if (off > 0) b.addQueryParameter("timeOffset", off.toString())
        } else {
            b.addQueryParameter("format", "raw")
        }
        val offset = if (plan.transcode) offsetSeconds(url) else 0
        return Resolved(b.build().toString(), songId, plan.transcode, quality, QueueBuffer.key(songId, plan.transcode, quality, offset))
    }

    /** True for the plain stream endpoint (the only URL the data source rewrites). */
    fun isStreamUrl(url: String): Boolean = url.substringBefore('#').substringBefore('?').endsWith("/rest/stream")

    /**
     * The now-playing format line. Untouched when playing the original ("FLAC · 44.1 kHz"); when transcoding it says
     * so: "Opus · 128 kbps (from FLAC)".
     */
    fun describe(original: String, transcoded: Boolean, quality: StreamQuality, suffix: String?): String {
        val kbps = quality.kbps
        if (!transcoded || kbps == null) return original
        val from = suffix?.takeIf { it.isNotBlank() }?.uppercase(Locale.ROOT)
        return "Opus · $kbps kbps" + (from?.let { " (from $it)" } ?: "")
    }
}

/**
 * Which setting applies right now. Cellular and any metered network (a hotspot, data-saver Wi-Fi) use the cellular
 * choice; unmetered Wi-Fi and Ethernet use the Wi-Fi one. Unknown (no network) counts as Wi-Fi: nothing will load anyway.
 */
object NetworkChoice {
    fun quality(cellular: Boolean, metered: Boolean, wifi: StreamQuality, mobile: StreamQuality): StreamQuality =
        if (cellular || metered) mobile else wifi
}
