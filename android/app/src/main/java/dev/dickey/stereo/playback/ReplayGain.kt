package dev.dickey.stereo.playback

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlin.math.log10
import kotlin.math.pow

/**
 * ReplayGain ("steady loudness"): which gain a song plays at. Pure rules, no player code. The shared rules (modes, source
 * priority, preamp, clipping) live in docs/design.md under "ReplayGain (shared)"; this is the port of linux/src/replaygain.rs,
 * keep the two in step.
 */
const val PREAMP_MIN = -6.0
const val PREAMP_MAX = 6.0
private const val GAIN_MIN = -60.0
private const val GAIN_MAX = 20.0

/** The OpenSubsonic `replayGain` object of a song. Gains in dB, peaks linear (1.0 = full scale). */
@Serializable
data class ReplayGain(
    val trackGain: Double? = null,
    val albumGain: Double? = null,
    val trackPeak: Double? = null,
    val albumPeak: Double? = null,
    /** Added to the track or album gain (Opus output gain). */
    val baseGain: Double? = null,
    /** Used only when the song has neither a track nor an album gain. */
    val fallbackGain: Double? = null,
) {
    fun toJson(): String = JSON.encodeToString(serializer(), this)

    companion object {
        private val JSON = Json { ignoreUnknownKeys = true; encodeDefaults = false }
        fun fromJson(s: String?): ReplayGain? = s?.let { runCatching { JSON.decodeFromString(serializer(), it) }.getOrNull() }
    }
}

/** The same values as read from the tags of the stream itself (REPLAYGAIN_* tags). */
data class TagGain(
    val trackGain: Double? = null,
    val albumGain: Double? = null,
    val trackPeak: Double? = null,
    val albumPeak: Double? = null,
) {
    val isEmpty: Boolean get() = trackGain == null && albumGain == null

    /** Tags arrive in pieces (a later batch may carry only the peak): keep what was already seen. */
    fun merge(newer: TagGain) = TagGain(
        newer.trackGain ?: trackGain, newer.albumGain ?: albumGain, newer.trackPeak ?: trackPeak, newer.albumPeak ?: albumPeak,
    )

    companion object {
        /**
         * Reads tag (key, value) pairs; keys are case-insensitive. Values look like "-6.50 dB" or "0.977". Opus
         * `R128_TRACK_GAIN` / `R128_ALBUM_GAIN` (Q7.8 fixed point against -23 LUFS) stand in when no REPLAYGAIN_* gain is
         * there: ReplayGain's reference is -18 LUFS, so dB = value / 256 + 5.
         */
        fun fromPairs(pairs: Iterable<Pair<String, String>>): TagGain {
            var tg: Double? = null; var ag: Double? = null; var tp: Double? = null; var ap: Double? = null
            var rt: Double? = null; var ra: Double? = null
            for ((k, v) in pairs) {
                when (k.trim().uppercase()) {
                    "REPLAYGAIN_TRACK_GAIN" -> tg = number(v) ?: tg
                    "REPLAYGAIN_ALBUM_GAIN" -> ag = number(v) ?: ag
                    "REPLAYGAIN_TRACK_PEAK" -> tp = number(v) ?: tp
                    "REPLAYGAIN_ALBUM_PEAK" -> ap = number(v) ?: ap
                    "R128_TRACK_GAIN" -> rt = number(v)?.let { it / 256.0 + 5.0 } ?: rt
                    "R128_ALBUM_GAIN" -> ra = number(v)?.let { it / 256.0 + 5.0 } ?: ra
                }
            }
            return TagGain(tg ?: rt, ag ?: ra, tp, ap)
        }

        /** The leading number of "-6.50 dB", tolerant of a comma decimal; null when there is none or it is not finite. */
        fun number(s: String): Double? {
            val m = Regex("""[-+]?\d+(?:[.,]\d+)?(?:[eE][-+]?\d+)?""").find(s.trim()) ?: return null
            return m.value.replace(',', '.').toDoubleOrNull()?.takeIf { it.isFinite() }
        }
    }
}

enum class Mode(val label: String) { Off("Off"), Track("Track"), Album("Album") }

data class ReplayGainSettings(
    val mode: Mode = Mode.Off,
    /** -6..+6 dB, added to a song's tagged gain. */
    val preampDb: Double = 0.0,
    /** Lower the gain of a song just enough that its peak does not pass full scale. */
    val preventClipping: Boolean = true,
) {
    fun clamped() = copy(preampDb = if (preampDb.isFinite()) preampDb.coerceIn(PREAMP_MIN, PREAMP_MAX) else 0.0)
}

/** Where the applied gain came from. */
enum class Origin { None, Server, Stream, Fallback }

data class Applied(val db: Double, val origin: Origin) {
    /** The linear factor for the PCM gain stage. */
    fun linear(): Double = dbToLinear(db).coerceIn(0.0, 10.0)

    companion object { val UNITY = Applied(0.0, Origin.None) }
}

fun dbToLinear(db: Double): Double = 10.0.pow(db / 20.0)

private fun good(v: Double?): Double? = v?.takeIf { it.isFinite() }
private fun goodPeak(v: Double?): Double? = v?.takeIf { it.isFinite() && it > 0.0 }

/** (gain, peak) for the mode: album mode prefers the album values, track mode the track values; either falls back to the other kind. */
private fun pick(useAlbum: Boolean, tg: Double?, ag: Double?, tp: Double?, ap: Double?): Pair<Double, Double?>? {
    val track = good(tg)?.let { it to goodPeak(tp) }
    val album = good(ag)?.let { it to goodPeak(ap) }
    return if (useAlbum) album ?: track else track ?: album
}

object ReplayGainRules {
    /**
     * The gain a song plays at. [albumInOrder]: the song plays as part of its own album, in album order (what Album mode
     * needs to use the album gain; otherwise the track gain is used).
     */
    fun compute(settings: ReplayGainSettings, albumInOrder: Boolean, server: ReplayGain?, tags: TagGain?): Applied {
        val st = settings.clamped()
        if (st.mode == Mode.Off) return Applied.UNITY
        val useAlbum = st.mode == Mode.Album && albumInOrder
        var origin = Origin.None
        var found: Pair<Double, Double?>? = null
        server?.let { s ->
            pick(useAlbum, s.trackGain, s.albumGain, s.trackPeak, s.albumPeak)?.let { (g, p) ->
                found = (g + (good(s.baseGain) ?: 0.0)) to p
                origin = Origin.Server
            }
        }
        if (found == null) tags?.let { t ->
            pick(useAlbum, t.trackGain, t.albumGain, t.trackPeak, t.albumPeak)?.let { found = it; origin = Origin.Stream }
        }
        val f = found
        if (f != null) {
            var db = f.first + st.preampDb
            // the loudest sample must stay at or under full scale
            if (st.preventClipping) f.second?.let { db = minOf(db, -20.0 * log10(it)) }
            return Applied(db.coerceIn(GAIN_MIN, GAIN_MAX), origin)
        }
        // Untagged: the server's fallback gain as it is (no preamp, no peak to protect), otherwise unity.
        return good(server?.fallbackGain)?.let { Applied(it.coerceIn(GAIN_MIN, GAIN_MAX), Origin.Fallback) } ?: Applied.UNITY
    }

    /**
     * Whether a song plays "as part of its own album, in order": the queue is one album (every song has the same album id,
     * which is the current song's), it was started from an album page or tile, and shuffle is off.
     */
    fun albumInOrder(fromAlbum: Boolean, shuffle: Boolean, songAlbumId: String?, queueAlbumIds: Collection<String?>): Boolean =
        fromAlbum && !shuffle && songAlbumId != null && queueAlbumIds.all { it == songAlbumId }
}
