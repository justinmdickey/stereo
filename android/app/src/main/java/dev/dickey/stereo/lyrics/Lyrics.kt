package dev.dickey.stereo.lyrics

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File
import java.security.MessageDigest

/*
 * Synced lyrics: the LRC parser, current-line lookup, the source fallback chain and the on-disk cache. Pure except
 * for [Fetch] and the cache file, so it is unit tested. Mirrors linux/src/lyrics.rs; the rules are written down in
 * docs/design.md ("Lyrics (shared)"). The HTTP side is LyricsApi.kt, the view is ui/nowplaying/LyricsView.kt.
 */

/** Where a text came from; "LRCLIB" is credited in the UI. */
@Serializable
enum class Origin { Server, Lrclib }

@Serializable
data class Line(
    /** Start in milliseconds on the song's timeline (offset already applied); null in plain lyrics. */
    val startMs: Long?,
    val text: String,
)

@Serializable
data class Lyrics(
    val lines: List<Line>,
    val synced: Boolean,
    val instrumental: Boolean,
    val origin: Origin,
    /** The LRC `[length:]` tag: after it nothing is current any more. */
    val lengthMs: Long? = null,
) {
    /** Something to show: lines with text, or the instrumental flag. */
    val isUsable: Boolean get() = instrumental || lines.any { it.text.isNotBlank() }

    companion object {
        fun instrumental(origin: Origin) = Lyrics(emptyList(), synced = false, instrumental = true, origin = origin)
    }
}

// ---------------------------------------------------------------- LRC

private fun isDigits(s: String) = s.isNotEmpty() && s.all { it in '0'..'9' }

/**
 * `mm:ss`, `mm:ss.f`, `mm:ss.ff`, `mm:ss.fff` (also `:` before the fraction) to milliseconds. Minutes may exceed 59.
 * A fraction is a decimal fraction: `.5` is 500 ms, `.05` is 50 ms; digits past three are ignored.
 */
fun parseStamp(s: String): Long? {
    val c = s.indexOf(':')
    if (c < 0) return null
    val min = s.substring(0, c)
    val rest = s.substring(c + 1)
    val f = rest.indexOfFirst { it == '.' || it == ':' }
    val sec = if (f >= 0) rest.substring(0, f) else rest
    val frac = if (f >= 0) rest.substring(f + 1) else null
    if (!isDigits(min) || !isDigits(sec)) return null
    val ms = when {
        frac == null -> 0L
        isDigits(frac) -> {
            val t = frac.take(3)
            t.toLong() * pow10(3 - t.length)
        }
        else -> return null
    }
    val m = min.toLongOrNull() ?: return null
    val sc = sec.toLongOrNull() ?: return null
    return (m * 60 + sc) * 1000 + ms
}

private fun pow10(n: Int): Long {
    var r = 1L
    repeat(n) { r *= 10 }
    return r
}

/** Drops enhanced-LRC word tags (`<00:12.50>`) from a line's text and squeezes the whitespace. */
fun stripWordTags(text: String): String {
    val out = StringBuilder(text.length)
    var rest = text
    while (true) {
        val i = rest.indexOf('<')
        if (i < 0) break
        val tail = rest.substring(i)
        val j = tail.indexOf('>')
        if (j >= 0 && parseStamp(tail.substring(1, j)) != null) {
            out.append(rest, 0, i)
            rest = tail.substring(j + 1)
        } else {
            out.append(rest, 0, i + 1)
            rest = tail.substring(1)
        }
    }
    out.append(rest)
    return out.toString().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
}

class Lrc(val lines: List<Line>, val lengthMs: Long?)

/**
 * Parses LRC text. Several leading stamps (`[00:12.00][01:30.50]text`) make one line each; `[offset:+500]` makes
 * lines appear 500 ms sooner (start = stamp - offset, never below 0); `[length:mm:ss]` is kept; the other tags
 * are dropped; lines without a stamp are dropped; empty text is kept (an instrumental gap); output is sorted by
 * time, equal times keep file order. `lines` is empty when the text has no stamps at all (plain lyrics).
 */
fun parseLrc(input: String): Lrc {
    val stamped = ArrayList<Pair<Long, String>>()
    var offsetMs = 0L
    var lengthMs: Long? = null
    for (raw in input.trimStart('﻿').lines()) {
        var rest = raw.trimStart()
        val stamps = ArrayList<Long>()
        while (rest.startsWith("[")) {
            val end = rest.indexOf(']')
            if (end < 0) break
            val tag = rest.substring(1, end)
            val ms = parseStamp(tag)
            if (ms != null) {
                stamps += ms
            } else {
                val c = tag.indexOf(':')
                if (c < 0) break
                val k = tag.substring(0, c).trim().lowercase()
                val v = tag.substring(c + 1)
                when (k) {
                    "offset" -> offsetMs = v.trim().trimStart('+').toLongOrNull() ?: 0L
                    "length" -> lengthMs = parseStamp(v.trim())
                }
            }
            rest = rest.substring(end + 1).trimStart()
        }
        if (stamps.isEmpty()) continue
        val text = stripWordTags(rest)
        for (s in stamps) stamped += s to text
    }
    val lines = stamped.sortedBy { it.first } // stable
        .map { (s, t) -> Line((s - offsetMs).coerceAtLeast(0), t) }
    return Lrc(lines, lengthMs)
}

/** Plain text to lines (CRLF safe, outer blank lines dropped, inner blank lines kept as paragraph gaps). */
fun plainLines(text: String): List<Line> {
    val lines = text.trimStart('﻿').lines().map { Line(null, it.trimEnd()) }.toMutableList()
    while (lines.isNotEmpty() && lines.last().text.isEmpty()) lines.removeAt(lines.lastIndex)
    while (lines.isNotEmpty() && lines.first().text.isEmpty()) lines.removeAt(0)
    return lines
}

/** LRC text if it has stamps, otherwise plain text. */
fun fromText(text: String, origin: Origin): Lyrics {
    val lrc = parseLrc(text)
    if (lrc.lines.isNotEmpty()) return Lyrics(lrc.lines, synced = true, instrumental = false, origin = origin, lengthMs = lrc.lengthMs)
    return Lyrics(plainLines(text), synced = false, instrumental = false, origin = origin)
}

/**
 * The line that is current at [posMs]: the last one that has started. Null before the first line and once the
 * `[length]` has passed. Not meaningful for plain lyrics.
 */
fun currentLine(l: Lyrics, posMs: Long): Int? {
    if (!l.synced) return null
    if (l.lengthMs != null && posMs >= l.lengthMs) return null
    val n = l.lines.count { (it.startMs ?: Long.MAX_VALUE) <= posMs } // sorted, so a prefix
    return if (n == 0) null else n - 1
}

/** The line to highlight and centre for [current]: itself, or the nearest earlier line that has text. */
fun displayIndex(l: Lyrics, current: Int?): Int? {
    if (current == null) return null
    for (i in current downTo 0) if (l.lines[i].text.isNotBlank()) return i
    return null
}

// ---------------------------------------------------------------- sources

/** A server's structured lyrics (OpenSubsonic `structuredLyrics` entry). Positive offset = lines appear sooner. */
data class Structured(val synced: Boolean, val offsetMs: Long, val lines: List<Pair<Long?, String>>)

/** One LRCLIB record. */
data class LrcRecord(
    val trackName: String = "",
    val duration: Double? = null,
    val instrumental: Boolean = false,
    val plain: String? = null,
    val synced: String? = null,
)

/** What the lookup knows about the song. */
data class Query(val songId: String, val title: String, val artist: String, val album: String? = null, val durationSecs: Int? = null)

/** A step that failed for a reason that may pass (offline, timeout, 5xx): the answer is then "unknown", not "none". */
class Transient(val msg: String) : Exception(msg)

/** The network side of the chain. "The server has no such thing" (API error, 404, unsupported) is an empty answer; only real failures throw [Transient]. */
interface Fetch {
    /** Does the server advertise `songLyrics` in `getOpenSubsonicExtensions`? */
    suspend fun hasSongLyrics(): Boolean
    suspend fun structured(songId: String): List<Structured>
    suspend fun legacy(artist: String, title: String): String?
    suspend fun lrclibGet(q: Query): LrcRecord?
    suspend fun lrclibSearch(q: Query): List<LrcRecord>
}

sealed interface Outcome {
    data class Found(val lyrics: Lyrics) : Outcome
    /** Every source answered and none has lyrics. Cached, retried after [NONE_TTL_SECS]. */
    data object NotFound : Outcome
    /** Nothing found and some source could not be asked. Never cached. */
    data class Failed(val reason: String) : Outcome
}

/** From a server's list, the best entry: synced before plain, then the first. Entries without text are skipped. */
fun pickStructured(list: List<Structured>): Lyrics? {
    val usable = list.filter { s -> s.lines.any { it.second.isNotBlank() } }
    val best = usable.firstOrNull { it.synced } ?: usable.firstOrNull() ?: return null
    val synced = best.synced && best.lines.all { it.first != null }
    var lines = best.lines.map { (s, t) ->
        Line(if (synced) s?.let { (it - best.offsetMs).coerceAtLeast(0) } else null, t.trimEnd())
    }
    if (synced) lines = lines.sortedBy { it.startMs } // stable
    return Lyrics(lines, synced, instrumental = false, origin = Origin.Server)
}

/** An LRCLIB record to lyrics: instrumental flag first, then synced, then plain. */
fun fromRecord(r: LrcRecord): Lyrics? {
    if (r.instrumental) return Lyrics.instrumental(Origin.Lrclib)
    for (text in listOfNotNull(r.synced, r.plain)) {
        val l = fromText(text, Origin.Lrclib)
        if (l.isUsable) return l
    }
    return null
}

private fun norm(s: String): String = buildString { s.forEach { if (it.isLetterOrDigit()) append(it.lowercaseChar()) } }

/**
 * The best search hit: the title must match (ignoring case and punctuation), the duration must be within 5 s when
 * both are known; synced beats plain, then the closer duration wins.
 */
fun bestSearchHit(q: Query, hits: List<LrcRecord>): Lyrics? {
    val want = norm(q.title)
    class Cand(val plain: Boolean, val gap: Double, val l: Lyrics)
    val cands = hits.filter { norm(it.trackName) == want }.mapNotNull { h ->
        val gap = if (q.durationSecs != null && h.duration != null) Math.abs(q.durationSecs - h.duration) else 0.0
        if (gap > 5.0) return@mapNotNull null
        val l = fromRecord(h) ?: return@mapNotNull null
        Cand(!l.synced && !l.instrumental, gap, l)
    }
    return cands.sortedWith(compareBy<Cand> { it.plain }.thenBy { it.gap }).firstOrNull()?.l
}

/**
 * The chain: the server's structured lyrics (only when it advertises `songLyrics`), then the legacy `getLyrics`,
 * then LRCLIB `get`, then LRCLIB `search`. The first source with usable lyrics wins. A transient failure of one
 * step moves on to the next; if nothing is found and any step failed, the answer is `Failed`, not `NotFound`.
 */
suspend fun resolve(f: Fetch, q: Query): Outcome {
    var failure: String? = null
    if (f.hasSongLyrics()) {
        try {
            pickStructured(f.structured(q.songId))?.let { return Outcome.Found(it) }
        } catch (e: Transient) { failure = e.msg }
    }
    try {
        f.legacy(q.artist, q.title)?.let { text ->
            val l = fromText(text, Origin.Server)
            if (l.isUsable) return Outcome.Found(l)
        }
    } catch (e: Transient) { failure = e.msg }
    try {
        f.lrclibGet(q)?.let { r -> fromRecord(r)?.let { return Outcome.Found(it) } }
    } catch (e: Transient) { failure = e.msg }
    try {
        bestSearchHit(q, f.lrclibSearch(q))?.let { return Outcome.Found(it) }
    } catch (e: Transient) { failure = e.msg }
    return failure?.let { Outcome.Failed(it) } ?: Outcome.NotFound
}

// ---------------------------------------------------------------- cache

/** "None found" is asked again after this long; found lyrics are refreshed after [FOUND_TTL_SECS]. */
const val NONE_TTL_SECS = 7L * 86_400
const val FOUND_TTL_SECS = 30L * 86_400

@Serializable
data class CacheEntry(
    /** Unix seconds. */
    val at: Long,
    val lyrics: Lyrics? = null,
) {
    fun isFresh(now: Long): Boolean {
        val ttl = if (lyrics != null) FOUND_TTL_SECS else NONE_TTL_SECS
        return (now - at).coerceAtLeast(0) < ttl
    }
}

private val cacheJson = Json { ignoreUnknownKeys = true; encodeDefaults = true }

private fun md5Hex(s: String): String = MessageDigest.getInstance("MD5").digest(s.toByteArray()).joinToString("") { "%02x".format(it) }

/** One file per song and account (song ids are only unique per server): md5("<server>|<user>\n<song id>").json. */
fun cachePath(dir: File, accountKey: String, songId: String): File = File(dir, md5Hex("$accountKey\n$songId") + ".json")

fun readCache(f: File): CacheEntry? = try {
    cacheJson.decodeFromString(CacheEntry.serializer(), f.readText())
} catch (e: Exception) { null }

fun writeCache(f: File, e: CacheEntry) {
    try {
        f.parentFile?.mkdirs()
        val tmp = File(f.parentFile, f.name + ".tmp")
        tmp.writeText(cacheJson.encodeToString(CacheEntry.serializer(), e))
        if (!tmp.renameTo(f)) { f.writeText(tmp.readText()); tmp.delete() }
    } catch (_: Exception) {}
}

/**
 * Cache first, then the chain. A fresh entry (found or "none") answers without any request. A stale one is
 * refreshed, and kept as the answer when the refresh fails (offline replay). A failed lookup is never cached.
 */
suspend fun loadLyrics(f: Fetch, q: Query, path: File, now: Long): Outcome {
    val cached = readCache(path)
    if (cached != null && cached.isFresh(now)) return cached.asOutcome()
    return when (val r = resolve(f, q)) {
        is Outcome.Found -> { writeCache(path, CacheEntry(now, r.lyrics)); r }
        Outcome.NotFound -> { writeCache(path, CacheEntry(now, null)); r }
        is Outcome.Failed -> cached?.asOutcome() ?: r
    }
}

private fun CacheEntry.asOutcome(): Outcome = lyrics?.let { Outcome.Found(it) } ?: Outcome.NotFound
