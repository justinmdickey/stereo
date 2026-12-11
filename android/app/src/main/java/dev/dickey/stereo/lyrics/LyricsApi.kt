package dev.dickey.stereo.lyrics

import dev.dickey.stereo.BuildConfig
import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.api.SubsonicException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit

const val LRCLIB_USER_AGENT = "Stereo (https://github.com/justinmdickey/stereo)"

/** The HTTP side of the lyrics chain: the Navidrome endpoints through [client], LRCLIB through [http]. */
class ApiFetch(
    private val client: SubsonicClient,
    private val serverKey: String,
    http: OkHttpClient,
    /** Debug builds can move this (`-PlrclibUrl=`); release builds always use lrclib.net. */
    private val lrclib: String = BuildConfig.LRCLIB_URL.trimEnd('/'),
) : Fetch {
    private val http = http.newBuilder().callTimeout(15, TimeUnit.SECONDS).build()
    private val json = Json { ignoreUnknownKeys = true }

    override suspend fun hasSongLyrics(): Boolean {
        extCache[serverKey]?.let { return it }
        return try {
            val has = "songLyrics" in client.openSubsonicExtensions()
            extCache[serverKey] = has
            has
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            // An API error or unparsable answer means "no"; unreachable right now means ask again next time.
            if (isNone(e)) extCache[serverKey] = false
            false
        }
    }

    override suspend fun structured(songId: String): List<Structured> =
        classify(emptyList()) { client.lyricsBySongId(songId).map(::parseStructured) }

    override suspend fun legacy(artist: String, title: String): String? = classify(null) { client.lyricsLegacy(artist, title) }

    override suspend fun lrclibGet(q: Query): LrcRecord? {
        val v = lrclibCall("/api/get", q, true) ?: return null
        return (v as? JsonObject)?.let(::parseRecord)
    }

    override suspend fun lrclibSearch(q: Query): List<LrcRecord> {
        val v = lrclibCall("/api/search", q, false) as? JsonArray ?: return emptyList()
        return v.mapNotNull { (it as? JsonObject)?.let(::parseRecord) }
    }

    private suspend fun lrclibCall(path: String, q: Query, full: Boolean): JsonElement? = withContext(Dispatchers.IO) {
        val url = try { (lrclib + path).toHttpUrl().newBuilder() } catch (e: IllegalArgumentException) { throw Transient("bad LRCLIB address") }
        url.addQueryParameter("track_name", q.title).addQueryParameter("artist_name", q.artist)
        if (full) {
            q.album?.takeIf { it.isNotEmpty() }?.let { url.addQueryParameter("album_name", it) }
            q.durationSecs?.let { url.addQueryParameter("duration", it.toString()) }
        }
        val req = Request.Builder().url(url.build()).header("User-Agent", LRCLIB_USER_AGENT).build()
        try {
            http.newCall(req).execute().use { r ->
                when {
                    r.code == 404 -> null
                    !r.isSuccessful -> throw Transient("LRCLIB HTTP ${r.code}")
                    else -> json.parseToJsonElement(r.body.string())
                }
            }
        } catch (e: IOException) {
            throw Transient(e.message ?: "network error")
        } catch (e: kotlinx.serialization.SerializationException) {
            throw Transient("bad LRCLIB answer")
        }
    }

    companion object {
        private val extCache = ConcurrentHashMap<String, Boolean>()

        /** "The server doesn't have that" (API error, 4xx, an answer we can't read) is an answer; the rest may pass. */
        fun isNone(e: Exception): Boolean = when (e) {
            is SubsonicException -> e.code >= 0 || !(e.message ?: "").contains(Regex("HTTP 5\\d\\d"))
            is kotlinx.serialization.SerializationException, is IllegalArgumentException -> true
            else -> false
        }

        suspend fun <T> classify(none: T, block: suspend () -> T): T = try {
            block()
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            if (isNone(e)) none else throw Transient(e.message ?: "network error")
        }

        fun parseStructured(v: JsonObject): Structured {
            val lines = (v["line"] as? JsonArray).orEmpty().map { l ->
                val o = l as? JsonObject
                val start = (o?.get("start") as? JsonPrimitive)?.let { it.longOrNull ?: it.doubleOrNull?.toLong() }?.coerceAtLeast(0)
                start to ((o?.get("value") as? JsonPrimitive)?.takeIf { it.isString }?.content ?: "")
            }
            return Structured(
                synced = (v["synced"] as? JsonPrimitive)?.booleanOrNull ?: false,
                offsetMs = (v["offset"] as? JsonPrimitive)?.longOrNull ?: 0L,
                lines = lines,
            )
        }

        fun parseRecord(o: JsonObject): LrcRecord {
            fun str(k: String) = (o[k] as? JsonPrimitive)?.takeIf { it.isString }?.content
            return LrcRecord(
                trackName = str("trackName") ?: str("name") ?: "",
                duration = (o["duration"] as? JsonPrimitive)?.doubleOrNull,
                instrumental = (o["instrumental"] as? JsonPrimitive)?.booleanOrNull ?: false,
                plain = str("plainLyrics"),
                synced = str("syncedLyrics"),
            )
        }
    }
}
