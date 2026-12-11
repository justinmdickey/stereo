package dev.dickey.stereo.radio

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.IOException

// JSON shapes per radio/stereo_radio/models.py and radio/README.md.

@Serializable
data class SubsonicAuthBody(
    val u: String,
    val t: String,
    val s: String,
)

@Serializable
data class CreateStationResponse(
    val station_id: String,
    val vibe: String? = null,
    /** "<name> Radio" for a seeded (artist/album/playlist) station; null for vibe stations. */
    val title: String? = null,
)

/** What a seeded station is built from: [type] is "artist", "album" or "playlist"; [id] the Navidrome id. */
data class RadioSeed(val type: String, val id: String)

/** A non-2xx answer from the radio backend; [code] lets callers tell a 404 from an outage. */
class RadioHttpException(val code: Int) : IOException("HTTP $code")

/** One playlist item: a Subsonic song or a DJ segment streamed from [audio_url] (null when TTS failed). */
@Serializable
data class RadioItem(
    val type: String,
    val id: String,
    val title: String? = null,
    val artist: String? = null,
    val album: String? = null,
    @SerialName("coverArt") val coverArt: String? = null,
    @SerialName("durationSec") val durationSec: Int? = null,
    val reason: String? = null,
    val text: String? = null,
    val audio_url: String? = null,
) {
    val isDj: Boolean get() = type == "dj"
}

@Serializable
data class NextResponse(
    val items: List<RadioItem>,
)

@Serializable
data class StationStateResponse(
    val station_id: String,
    val vibe: String? = null,
    val rules: JsonObject? = null,
)

@Serializable
data class CallinResponse(
    val reply: String,
    val vibe: String? = null,
    val rules: JsonObject,
)

@Serializable
data class PopularAlbum(val name: String, val listens: Long = 0)

@Serializable
data class PopularSong(val name: String, val album: String? = null, val listens: Long = 0)

/** An artist's albums and songs ranked by ListenBrainz listens, most played first. */
@Serializable
data class PopularityResponse(
    val albums: List<PopularAlbum> = emptyList(),
    val songs: List<PopularSong> = emptyList(),
)

/** `GET /v1/popularity/library`: listens per artist name, and per album. */
@Serializable
data class LibraryPopularityResponse(
    val artists: Map<String, Long> = emptyMap(),
    val albums: List<LibraryAlbumEntry> = emptyList(),
)

@Serializable
data class LibraryAlbumEntry(val artist: String = "", val name: String = "", val listens: Long = 0)

/**
 * Client for the radio backend. Every request URL carries the Subsonic token auth (u/s/t) from [auth] as query
 * params; JSON bodies that need it include the same map as "subsonic".
 */
class RadioApi(
    private val http: OkHttpClient,
    /** Base of the radio backend, e.g. "https://radio.example"; no trailing slash expected. */
    private val baseUrl: () -> String,
    /** Fresh u/s/t per request, or null when not signed in. */
    private val auth: () -> Map<String, String>?,
) {
    private val json = Json { ignoreUnknownKeys = true }

    /** [seed] wins over [vibe] on the server. */
    suspend fun createStation(vibe: String?, seed: RadioSeed? = null): CreateStationResponse {
        val body = buildJsonObject {
            if (seed != null) {
                put("seed", buildJsonObject { put("type", JsonPrimitive(seed.type)); put("id", JsonPrimitive(seed.id)) })
            } else if (vibe != null) put("vibe", JsonPrimitive(vibe))
            put("subsonic", authJson())
        }
        return withContext(Dispatchers.IO) { decode(post("/v1/stations", body)) }
    }

    suspend fun next(stationId: String, count: Int, recentlyPlayed: List<String>): NextResponse {
        val body = buildJsonObject {
            put("count", JsonPrimitive(count))
            putJsonArray("recently_played") { recentlyPlayed.forEach { add(JsonPrimitive(it)) } }
            put("subsonic", authJson())
        }
        return withContext(Dispatchers.IO) { decode(post("/v1/stations/$stationId/next", body)) }
    }

    /** [nowPlayingId]: the song the listener means by "this" (the server acts on "Less/More like this"). */
    suspend fun callIn(stationId: String, text: String, nowPlayingId: String? = null): CallinResponse {
        val body = buildJsonObject {
            put("text", JsonPrimitive(text))
            if (nowPlayingId != null) put("now_playing_id", JsonPrimitive(nowPlayingId))
            put("subsonic", authJson())
        }
        return withContext(Dispatchers.IO) { decode(post("/v1/stations/$stationId/callin", body)) }
    }

    /** [action]: played, skipped, liked or disliked. Returns nothing (server answers 204). */
    suspend fun feedback(stationId: String, songId: String, action: String) {
        val body = buildJsonObject {
            put("song_id", JsonPrimitive(songId))
            put("action", JsonPrimitive(action))
            put("subsonic", authJson())
        }
        withContext(Dispatchers.IO) { post("/v1/stations/$stationId/feedback", body) }
    }

    /**
     * Builds an AI playlist draft (nothing is written to Navidrome). [llm] is the user's custom endpoint, sent for this
     * request only. Building can take a minute, so this call has its own long timeout and is cancelled with the caller.
     */
    suspend fun draftPlaylist(
        prompt: String,
        length: DraftLength,
        seedSongId: String? = null,
        excludeIds: List<String> = emptyList(),
        llm: AiEndpoint? = null,
    ): DraftResponse {
        val body = buildDraftBody(prompt, length, seedSongId, excludeIds, llm, authJson())
        val client = http.newBuilder().readTimeout(150, java.util.concurrent.TimeUnit.SECONDS).build()
        val call = client.newCall(
            Request.Builder().url(url("/v1/playlists/draft"))
                .post(body.toString().toRequestBody("application/json".toMediaType())).build(),
        )
        val text = kotlinx.coroutines.suspendCancellableCoroutine<String> { cont ->
            cont.invokeOnCancellation { call.cancel() }
            call.enqueue(object : okhttp3.Callback {
                override fun onFailure(call: okhttp3.Call, e: IOException) { if (cont.isActive) cont.resumeWith(Result.failure(e)) }
                override fun onResponse(call: okhttp3.Call, response: okhttp3.Response) {
                    response.use {
                        if (!it.isSuccessful) cont.resumeWith(Result.failure(RadioHttpException(it.code)))
                        else cont.resumeWith(runCatching { it.body.string() })
                    }
                }
            })
        }
        return json.decodeFromString(DraftResponse.serializer(), text)
    }

    /** The Discover shelves. [refresh] skips the server's 3 h page cache. */
    suspend fun discover(refresh: Boolean = false): DiscoverResponse = withContext(Dispatchers.IO) {
        val u = url("/v1/discover").newBuilder().apply { if (refresh) addQueryParameter("refresh", "true") }.build()
        http.newCall(Request.Builder().url(u).get().build()).execute().use { resp ->
            if (!resp.isSuccessful) throw RadioHttpException(resp.code)
            Discover.parse(resp.body.string())
        }
    }

    /** Sends an artist or album to Lidarr. Throws [RadioHttpException] (503 not set up, 502 refused). */
    suspend fun requestDiscover(item: DiscoverItem) {
        withContext(Dispatchers.IO) { post("/v1/discover/request", Discover.requestBody(item)) }
    }

    /** "Not interested": the server hides the artist or album from this listener's Discover for good. */
    suspend fun hideDiscover(item: DiscoverItem) {
        withContext(Dispatchers.IO) { post("/v1/discover/hide", Discover.hideBody(item)) }
    }

    /** Undo [hideDiscover] for a row of the hidden list. */
    suspend fun unhideDiscover(h: HiddenItem) {
        withContext(Dispatchers.IO) { post("/v1/discover/unhide", Discover.hideBody(h.kind, h.name, h.artist, h.mbid)) }
    }

    /** Everything marked "Not interested", newest first. */
    suspend fun hiddenDiscover(): List<HiddenItem> = withContext(Dispatchers.IO) {
        http.newCall(Request.Builder().url(url("/v1/discover/hidden")).get().build()).execute().use { resp ->
            if (!resp.isSuccessful) throw RadioHttpException(resp.code)
            Discover.parseHidden(resp.body.string())
        }
    }

    // ---- Requests (docs/design.md "Requests (shared)"); every call carries u/t/s like Discover ----

    /** `GET /v1/requests/search?q=`. 503 = Lidarr not set up. */
    suspend fun requestSearch(q: String): ReqSearchResponse = withContext(Dispatchers.IO) {
        Requests.parseSearch(get(url("/v1/requests/search").newBuilder().addQueryParameter("q", q).build()))
    }

    suspend fun requestArtist(mbid: String): ReqArtistPage = withContext(Dispatchers.IO) {
        Requests.parseArtist(get(url("/v1/requests/artist/$mbid")))
    }

    suspend fun requestOptions(): ReqOptions = withContext(Dispatchers.IO) { Requests.parseOptions(get(url("/v1/requests/options"))) }

    suspend fun requestArtistAdd(body: JsonObject): ReqAddResult = withContext(Dispatchers.IO) { Requests.parseAdd(post("/v1/requests/artist", body)) }

    suspend fun requestAlbumAdd(body: JsonObject): ReqAddResult = withContext(Dispatchers.IO) { Requests.parseAdd(post("/v1/requests/album", body)) }

    /** The listener's requests. [refresh] skips the server's 5 s cache. */
    suspend fun requests(refresh: Boolean = false): ReqList = withContext(Dispatchers.IO) {
        val u = url("/v1/requests").newBuilder().apply { if (refresh) addQueryParameter("refresh", "true") }.build()
        Requests.parseList(get(u))
    }

    suspend fun requestRetry(id: String) { withContext(Dispatchers.IO) { postUrl(itemUrl(id, "retry"), JsonObject(emptyMap())) } }

    /** Removes the row from the list only; Lidarr is untouched. */
    suspend fun requestDismiss(id: String) { withContext(Dispatchers.IO) { postUrl(itemUrl(id, "dismiss"), JsonObject(emptyMap())) } }

    private fun itemUrl(id: String, action: String): HttpUrl =
        url("/v1/requests").newBuilder().addPathSegment(id).addPathSegment(action).build()

    private fun postUrl(u: HttpUrl, body: JsonObject): String {
        val request = Request.Builder().url(u).post(body.toString().toRequestBody("application/json".toMediaType())).build()
        return http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) throw RadioHttpException(response.code)
            response.body.string()
        }
    }

    private fun get(u: HttpUrl): String =
        http.newCall(Request.Builder().url(u).get().build()).execute().use { resp ->
            if (!resp.isSuccessful) throw RadioHttpException(resp.code)
            resp.body.string()
        }

    suspend fun stationExists(stationId: String): Boolean = withContext(Dispatchers.IO) {
        http.newCall(Request.Builder().url(url("/v1/stations/$stationId")).get().build()).execute().use { resp ->
            if (resp.code == 404) false
            else {
                if (!resp.isSuccessful) throw IOException("HTTP ${resp.code}")
                true
            }
        }
    }

    /** The station's vibe and rules, or null when it no longer exists. */
    suspend fun station(stationId: String): StationStateResponse? = withContext(Dispatchers.IO) {
        http.newCall(Request.Builder().url(url("/v1/stations/$stationId")).get().build()).execute().use { resp ->
            if (resp.code == 404) null
            else {
                if (!resp.isSuccessful) throw IOException("HTTP ${resp.code}")
                json.decodeFromString(StationStateResponse.serializer(), resp.body!!.string())
            }
        }
    }

    suspend fun popularity(artist: String, musicBrainzId: String?): PopularityResponse = withContext(Dispatchers.IO) {
        val u = url("/v1/popularity").newBuilder().addQueryParameter("artist", artist)
            .apply { if (!musicBrainzId.isNullOrBlank()) addQueryParameter("mbid", musicBrainzId) }.build()
        http.newCall(Request.Builder().url(u).get().build()).execute().use { resp ->
            if (!resp.isSuccessful) throw IOException("HTTP ${resp.code}")
            json.decodeFromString(PopularityResponse.serializer(), resp.body.string())
        }
    }

    suspend fun libraryPopularity(): LibraryPopularityResponse = withContext(Dispatchers.IO) {
        http.newCall(Request.Builder().url(url("/v1/popularity/library")).get().build()).execute().use { resp ->
            if (!resp.isSuccessful) throw IOException("HTTP ${resp.code}")
            json.decodeFromString(LibraryPopularityResponse.serializer(), resp.body.string())
        }
    }

    /**
     * A GET of a genre-cleanup endpoint (`/v1/genres/...`) as JSON. The u/t/s auth rides on every call: the server only
     * reads the library from a credentialed request, and answers `{"ready": false}` to one without.
     */
    suspend fun genresJson(path: String, query: List<Pair<String, String>> = emptyList()): JsonObject = withContext(Dispatchers.IO) {
        val u = url(path).newBuilder().apply { for ((k, v) in query) addQueryParameter(k, v) }.build()
        val client = http.newBuilder().readTimeout(60, java.util.concurrent.TimeUnit.SECONDS).build()
        client.newCall(Request.Builder().url(u).get().build()).execute().use { resp ->
            if (!resp.isSuccessful) throw RadioHttpException(resp.code)
            json.parseToJsonElement(resp.body.string()).jsonObject
        }
    }

    /** Direct stream URL for a DJ item, auth params included. [audioUrl] is the relative path from the API. */
    fun djAudioUrl(audioUrl: String): String = url(audioUrl).toString()

    private fun url(path: String): HttpUrl {
        val a = auth() ?: throw IOException("not signed in")
        val base = baseUrl().trim().trimEnd('/')
        if (base.isEmpty()) throw IOException("No radio server set. Add one in Settings")
        return (base + path).toHttpUrl().newBuilder()
            .apply { for ((key, value) in a) addQueryParameter(key, value) }
            .build()
    }

    private fun authJson(): JsonObject {
        val a = auth() ?: throw IOException("not signed in")
        return json.parseToJsonElement(
            json.encodeToString(SubsonicAuthBody.serializer(), SubsonicAuthBody(a["u"]!!, a["t"]!!, a["s"]!!)),
        ).jsonObject
    }

    private suspend fun post(path: String, body: JsonObject): String = withContext(Dispatchers.IO) {
        val request = Request.Builder().url(url(path))
            .post(body.toString().toRequestBody("application/json".toMediaType()))
            .build()
        http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) throw RadioHttpException(response.code)
            response.body.string()
        }
    }

    private inline fun <reified T> decode(body: String): T = json.decodeFromString(body)
}
