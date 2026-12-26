package dev.dickey.stereo.stats

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.util.concurrent.TimeUnit

/** A non-2xx answer from the stats service. */
class StatsHttpException(val code: Int, message: String = "HTTP $code") : Exception(message)

/** The numbers were asked for without the Spotify history, and the server (an older one) put it in anyway. */
class SpotifySwitchMissing : Exception("the stats service cannot leave out the Spotify history")

/** The answer to a bundle request that carried `have=<etag>`. */
sealed interface BundleResult {
    data object NotModified : BundleResult
    data class Fresh(val bundle: Bundle) : BundleResult
}

/**
 * The stats service (docs/stats-design.md 2.7), at `<server URL>/stereo-stats`. Every call carries the same u/t/s
 * sign-in the Subsonic calls use, made fresh per request by [auth]. Returns the parsed bodies; errors are
 * [StatsHttpException] (an answer) or IOException (no answer).
 */
class StatsApi(
    private val http: OkHttpClient,
    /** The Navidrome server URL; the stats base is this plus /stereo-stats. */
    private val serverUrl: () -> String?,
    private val auth: () -> Map<String, String>?,
    /** Read only what Stereo counted itself, not the imported Spotify history. */
    val ownOnly: Boolean = false,
) {
    /** The offline pack covers the whole history: a slow server may need much longer for it than for anything else. */
    private val patient by lazy { http.newBuilder().readTimeout(BUNDLE_TIMEOUT_S, TimeUnit.SECONDS).build() }

    private fun url(vararg segments: String, params: List<Pair<String, String>> = emptyList()): HttpUrl {
        val base = serverUrl()?.takeIf { it.isNotBlank() } ?: throw java.io.IOException("not signed in")
        val b = base.trimEnd('/').toHttpUrl().newBuilder().addPathSegment("stereo-stats")
        for (s in segments) b.addPathSegment(s)
        for ((k, v) in auth() ?: throw java.io.IOException("not signed in")) b.addQueryParameter(k, v)
        for ((k, v) in params) b.addQueryParameter(k, v)
        if (ownOnly) b.addQueryParameter("spotify", "0")
        return b.build()
    }

    private suspend fun <T> get(u: HttpUrl, notModified: T? = null, client: OkHttpClient = http, parse: (String) -> T): T = withContext(Dispatchers.IO) {
        client.newCall(Request.Builder().url(u).build()).execute().use { r ->
            if (ownOnly && (r.isSuccessful || r.code == 304) && r.header(SPOTIFY_HEADER) != "off") throw SpotifySwitchMissing()
            if (r.code == 304 && notModified != null) return@use notModified
            if (!r.isSuccessful) throw StatsHttpException(r.code)
            parse(r.body.string())
        }
    }

    /** One batch of play events (at most 200). The reply lists the ids the server is finished with. */
    suspend fun postPlays(events: List<StatsEvent>): PlaysReply = withContext(Dispatchers.IO) {
        val body = StatsJson.encodeToString(ListSerializer(StatsEvent.serializer()), events).toRequestBody("application/json".toMediaType())
        http.newCall(Request.Builder().url(url("v1", "plays")).post(body).build()).execute().use { r ->
            if (!r.isSuccessful) throw StatsHttpException(r.code)
            StatsJson.decodeFromString(PlaysReply.serializer(), r.body.string())
        }
    }

    /** The offline pack. With [have] (the cached etag) an unchanged pack answers 304. */
    suspend fun bundle(have: String?): BundleResult =
        get(url("v1", "stats", "bundle", params = listOfNotNull(have?.takeIf { it.isNotEmpty() }?.let { "have" to it })), notModified = BundleResult.NotModified, client = patient) {
            BundleResult.Fresh(StatsJson.decodeFromString(Bundle.serializer(), it))
        }

    suspend fun coverage(): Coverage =
        get(url("v1", "stats", "coverage")) { StatsJson.decodeFromString(Coverage.serializer(), it) }

    /** A standard, year or month range ([range]), or `custom` with [from] and [to] (YYYY-MM-DD). */
    suspend fun summary(range: String, from: String? = null, to: String? = null): Summary =
        get(url("v1", "stats", "summary", params = rangeParams(range, from, to))) { StatsJson.decodeFromString(Summary.serializer(), it) }

    /** One page of a ranked list. [kind]: artists, songs, albums, genres. [sort]: plays or time. */
    suspend fun top(kind: String, range: String, sort: String, limit: Int = 50, offset: Int = 0, from: String? = null, to: String? = null): TopPage =
        get(url("v1", "stats", "top", kind, params = rangeParams(range, from, to) + listOf("sort" to sort, "limit" to "$limit", "offset" to "$offset"))) {
            parseTop(it, kind)
        }

    suspend fun item(kind: String, id: String, range: String = "all"): ItemDetail =
        get(url("v1", "stats", "item", kind, id, params = listOf("range" to range))) { StatsJson.decodeFromString(ItemDetail.serializer(), it) }

    suspend fun wrappedList(): WrappedList =
        get(url("v1", "wrapped")) { StatsJson.decodeFromString(WrappedList.serializer(), it) }

    /** [period] is YYYY (the yearly deck) or YYYY-MM (the monthly recap). */
    suspend fun wrappedDeck(period: String): WrappedDeck =
        get(url("v1", "wrapped", period)) { StatsJson.decodeFromString(WrappedDeck.serializer(), it) }

    companion object {
        const val BUNDLE_TIMEOUT_S = 120L
        /** "off" on every answer that leaves out the Spotify history. */
        const val SPOTIFY_HEADER = "X-Stereo-Spotify"

        fun rangeParams(range: String, from: String?, to: String?): List<Pair<String, String>> =
            buildList {
                add("range" to range)
                if (range == "custom") { from?.let { add("from" to it) }; to?.let { add("to" to it) } }
            }

        /** Genres answer in their own item shape (plays can be fractional), everything else is [RankedItem]. */
        fun parseTop(body: String, kind: String): TopPage {
            val obj: JsonObject = StatsJson.parseToJsonElement(body).jsonObject
            val items = obj["items"] as? JsonArray ?: JsonArray(emptyList())
            val rest = JsonObject(obj - "items")
            val page = StatsJson.decodeFromJsonElement(TopPage.serializer(), rest)
            return if (kind == "genres") page.copy(genres = StatsJson.decodeFromJsonElement(ListSerializer(GenreItem.serializer()), items))
            else page.copy(items = StatsJson.decodeFromJsonElement(ListSerializer(RankedItem.serializer()), items))
        }
    }
}
