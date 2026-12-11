package dev.dickey.stereo.api

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import java.math.BigInteger
import java.security.MessageDigest
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Small OpenSubsonic client (JSON, token auth).
 *
 * Auth params per request: u, t = md5(password + salt), s = salt,
 * v = 1.16.1, c = [clientName] ("Stereo Android": the server reports it as `changedBy` on the play queue), f = json.
 */
class SubsonicClient(
    private val serverUrl: String,
    private val username: String,
    private val password: String,
    private val client: OkHttpClient = OkHttpClient(),
    private val json: Json = Json { ignoreUnknownKeys = true },
    val clientName: String = CLIENT_NAME,
) {
    private val apiVersion = "1.16.1"
    private val clientId = clientName

    suspend fun ping(): Boolean {
        val response = call("ping")
        return response["status"]?.jsonPrimitive?.content == "ok"
    }

    suspend fun getArtists(): Artists =
        json.decodeFromJsonElement(
            Artists.serializer(),
            call("getArtists")["artists"]!!.jsonObject,
        )

    suspend fun getArtist(id: String): Artist =
        json.decodeFromJsonElement(
            Artist.serializer(),
            call("getArtist", "id" to id)["artist"]!!.jsonObject,
        )

    suspend fun getAlbum(id: String): Album =
        json.decodeFromJsonElement(
            Album.serializer(),
            call("getAlbum", "id" to id)["album"]!!.jsonObject,
        )

    suspend fun getSong(id: String): Song =
        json.decodeFromJsonElement(
            Song.serializer(),
            call("getSong", "id" to id)["song"]!!.jsonObject,
        )

    /**
     * [type]: newest, recent, frequent, starred, random, alphabeticalByName, byYear (needs [fromYear] and [toYear]; from > to
     * sorts newest first) or byGenre (needs [genre]). [offset] pages.
     */
    suspend fun getAlbumList2(
        type: String,
        size: Int = 20,
        offset: Int = 0,
        genre: String? = null,
        fromYear: Int? = null,
        toYear: Int? = null,
    ): AlbumList {
        val params = buildList {
            add("type" to type)
            add("size" to size.toString())
            if (offset > 0) add("offset" to offset.toString())
            genre?.let { add("genre" to it) }
            fromYear?.let { add("fromYear" to it.toString()) }
            toYear?.let { add("toYear" to it.toString()) }
        }
        return json.decodeFromJsonElement(AlbumList.serializer(), call("getAlbumList2", *params.toTypedArray())["albumList2"]!!.jsonObject)
    }

    /** Every album of the library (pages of 500): the Genre map and the cleaned genre pages read their ids, artists and tags. */
    suspend fun getAllAlbums(): List<Album> {
        val out = ArrayList<Album>()
        var offset = 0
        while (offset < 30_000) {
            val page = getAlbumList2("alphabeticalByName", 500, offset = offset).album
            out += page
            if (page.size < 500) break
            offset += 500
        }
        return out
    }

    suspend fun getGenres(): List<Genre> =
        call("getGenres")["genres"]?.let { json.decodeFromJsonElement(Genres.serializer(), it.jsonObject).genre } ?: emptyList()

    /** The favourites (songs, albums, artists). */
    suspend fun getStarred2(): SearchResult =
        call("getStarred2")["starred2"]?.let { json.decodeFromJsonElement(SearchResult.serializer(), it.jsonObject) } ?: SearchResult()

    suspend fun getRandomSongs(size: Int = 50, genre: String? = null, fromYear: Int? = null, toYear: Int? = null): List<Song> {
        val params = buildList {
            add("size" to size.toString())
            genre?.let { add("genre" to it) }
            fromYear?.let { add("fromYear" to it.toString()) }
            toYear?.let { add("toYear" to it.toString()) }
        }
        return call("getRandomSongs", *params.toTypedArray())["randomSongs"]
            ?.let { json.decodeFromJsonElement(SongList.serializer(), it.jsonObject).song } ?: emptyList()
    }

    suspend fun getSongsByGenre(genre: String, count: Int = 50, offset: Int = 0): List<Song> =
        call("getSongsByGenre", "genre" to genre, "count" to count.toString(), "offset" to offset.toString())["songsByGenre"]
            ?.let { json.decodeFromJsonElement(SongList.serializer(), it.jsonObject).song } ?: emptyList()

    suspend fun search3(query: String, artistCount: Int = 5, albumCount: Int = 10, songCount: Int = 20): SearchResult =
        json.decodeFromJsonElement(
            SearchResult.serializer(),
            call(
                "search3",
                "query" to query,
                "artistCount" to artistCount.toString(),
                "albumCount" to albumCount.toString(),
                "songCount" to songCount.toString(),
            )["searchResult3"]!!.jsonObject,
        )

    suspend fun getPlaylists(): List<Playlist> =
        json.decodeFromJsonElement(
            Playlists.serializer(),
            call("getPlaylists")["playlists"]!!.jsonObject,
        ).playlist

    suspend fun getPlaylist(id: String): Playlist =
        json.decodeFromJsonElement(
            Playlist.serializer(),
            call("getPlaylist", "id" to id)["playlist"]!!.jsonObject,
        )

    /** Creates a playlist, optionally with songs. Navidrome returns the new playlist (OpenSubsonic, API 1.14+). */
    suspend fun createPlaylist(name: String, songIds: List<String> = emptyList()): Playlist? =
        call("createPlaylist", "name" to name, *songIds.map { "songId" to it }.toTypedArray())["playlist"]
            ?.let { json.decodeFromJsonElement(Playlist.serializer(), it.jsonObject) }

    /** Rename, append songs, and/or remove songs by their 0-based position in the playlist. */
    suspend fun updatePlaylist(
        id: String,
        name: String? = null,
        addSongIds: List<String> = emptyList(),
        removeIndexes: List<Int> = emptyList(),
    ) {
        val params = buildList {
            add("playlistId" to id)
            name?.let { add("name" to it) }
            addSongIds.forEach { add("songIdToAdd" to it) }
            removeIndexes.forEach { add("songIndexToRemove" to it.toString()) }
        }
        call("updatePlaylist", *params.toTypedArray())
    }

    suspend fun deletePlaylist(id: String) {
        call("deletePlaylist", "id" to id)
    }

    /** Favourite a song. */
    suspend fun star(id: String) {
        call("star", "id" to id)
    }

    /** Favourite or un-favourite an album ([param] "albumId") or an artist ("artistId"). */
    suspend fun setStarred(param: String, id: String, on: Boolean) {
        call(if (on) "star" else "unstar", param to id)
    }

    /** Remove a song from the favourites. */
    suspend fun unstar(id: String) {
        call("unstar", "id" to id)
    }

    /**
     * [submission] true counts the play; false only tells the server what is playing now. [timeMs] is when the play
     * happened (epoch ms), so a play reported late (it was queued offline) still lands at the right time.
     */
    suspend fun scrobble(id: String, submission: Boolean = true, timeMs: Long? = null) {
        val params = buildList {
            add("id" to id)
            add("submission" to submission.toString())
            if (timeMs != null) add("time" to timeMs.toString())
        }
        call("scrobble", *params.toTypedArray())
    }

    /**
     * Saves the play queue (what is queued, which song, how far in) so another device can pick it up. Sent as a
     * form POST because a long queue would overflow a GET URL; at most [PLAY_QUEUE_MAX] ids, centred on the current song.
     */
    suspend fun savePlayQueue(ids: List<String>, currentId: String?, positionMs: Long) {
        val w = PlayQueueWindow.around(ids, currentId, PLAY_QUEUE_MAX)
        val form = okhttp3.FormBody.Builder().apply {
            w.forEach { add("id", it) }
            if (currentId != null && currentId in w) add("current", currentId)
            add("position", positionMs.coerceAtLeast(0).toString())
        }.build()
        execute(Request.Builder().url(authedUrl("savePlayQueue")).post(form).build())
    }

    /** The saved play queue, or null when the server has none. */
    suspend fun getPlayQueue(): ServerPlayQueue? = parsePlayQueue(call("getPlayQueue")["playQueue"] as? JsonObject, json)

    /** Names of the OpenSubsonic extensions the server advertises (`getOpenSubsonicExtensions`). */
    suspend fun openSubsonicExtensions(): List<String> =
        (call("getOpenSubsonicExtensions")["openSubsonicExtensions"] as? kotlinx.serialization.json.JsonArray).orEmpty()
            .mapNotNull { (it as? JsonObject)?.get("name")?.jsonPrimitive?.content }

    /** `getLyricsBySongId`: the `structuredLyrics` entries (empty when the song has none). */
    suspend fun lyricsBySongId(id: String): List<JsonObject> =
        ((call("getLyricsBySongId", "id" to id)["lyricsList"] as? JsonObject)?.get("structuredLyrics") as? kotlinx.serialization.json.JsonArray)
            .orEmpty().mapNotNull { it as? JsonObject }

    /** Legacy `getLyrics`: the plain (or LRC) text, if any. */
    suspend fun lyricsLegacy(artist: String, title: String): String? =
        ((call("getLyrics", "artist" to artist, "title" to title)["lyrics"] as? JsonObject)?.get("value") as? kotlinx.serialization.json.JsonPrimitive)
            ?.content?.takeIf { it.isNotBlank() }

    /** Stream URL for direct playback (no request performed). [raw] asks for the untouched original file. */
    fun streamUrl(id: String, raw: Boolean = false): String =
        authedUrl("stream").newBuilder()
            .addQueryParameter("id", id)
            .apply { if (raw) addQueryParameter("format", "raw") } // raw = the original file, never transcoded (downloads)
            .build()
            .toString()

    /** Cover art URL (e.g. for Coil/Glide); [size] is optional. */
    fun coverArtUrl(coverArtId: String, size: Int? = null): String =
        authedUrl("getCoverArt").newBuilder()
            .addQueryParameter("id", coverArtId)
            .apply { size?.let { addQueryParameter("size", it.toString()) } }
            .build()
            .toString()

    /** Fresh token-auth params (new salt, t = md5(password + salt)) for one request; the caller sends them once. */
    fun authParams(): Map<String, String> {
        val salt = UUID.randomUUID().toString().replace("-", "").take(12)
        return mapOf("u" to username, "s" to salt, "t" to md5Hex(password + salt))
    }

    /** Every request, including stream and cover-art URLs handed to the player, carries a fresh salt + token. */
    private fun authedUrl(path: String): HttpUrl {
        val builder = serverUrl.trimEnd('/').toHttpUrl().newBuilder()
            .addPathSegment("rest").addPathSegment(path)
        for ((key, value) in authParams()) builder.addQueryParameter(key, value)
        return builder
            .addQueryParameter("v", apiVersion)
            .addQueryParameter("c", clientId)
            .addQueryParameter("f", "json")
            .build()
    }

    private suspend fun call(
        method: String,
        vararg params: Pair<String, String>,
    ): JsonObject {
        val builder = authedUrl(method).newBuilder()
        for ((key, value) in params) builder.addQueryParameter(key, value)
        return execute(Request.Builder().url(builder.build()).build())
    }

    private suspend fun execute(request: Request): JsonObject = withContext(Dispatchers.IO) {
        client.newCall(request).execute().use { response ->
            if (!response.isSuccessful) {
                throw SubsonicException(-1, "HTTP ${response.code}")
            }
            val body = response.body.string()
            val envelope = json.parseToJsonElement(body).jsonObject["subsonic-response"]
                ?: throw SubsonicException(-1, "missing subsonic-response")
            val obj = envelope.jsonObject
            val status = obj["status"]?.jsonPrimitive?.content
            if (status != "ok") {
                val error = obj["error"]?.let { json.decodeFromJsonElement(ApiError.serializer(), it) }
                throw SubsonicException(error?.code ?: -1, error?.message ?: "status=$status")
            }
            obj
        }
    }

    companion object {
        const val CLIENT_NAME = "Stereo Android"
        const val PLAY_QUEUE_MAX = 500

        fun md5Hex(input: String): String =
            BigInteger(1, MessageDigest.getInstance("MD5").digest(input.toByteArray()))
                .toString(16)
                .padStart(32, '0')
    }
}
/** Which ids of a long queue go to the server: at most [max], the current song kept inside the window. */
object PlayQueueWindow {
    fun around(ids: List<String>, currentId: String?, max: Int): List<String> {
        if (ids.size <= max) return ids
        val at = ids.indexOf(currentId).coerceAtLeast(0)
        val start = (at - max / 5).coerceAtLeast(0).coerceAtMost(ids.size - max)
        return ids.subList(start, start + max)
    }
}

/** `playQueue` from getPlayQueue; null for a missing or empty queue. [changed] is an ISO-8601 timestamp. */
fun parsePlayQueue(obj: JsonObject?, json: Json = Json { ignoreUnknownKeys = true }): ServerPlayQueue? {
    obj ?: return null
    val entries = (obj["entry"] as? kotlinx.serialization.json.JsonArray).orEmpty()
        .mapNotNull { runCatching { json.decodeFromJsonElement(Song.serializer(), it) }.getOrNull() }
    if (entries.isEmpty()) return null
    fun str(key: String) = (obj[key] as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.content.isNotEmpty() && it.content != "null" }?.content
    return ServerPlayQueue(
        entries = entries,
        currentId = str("current"),
        positionMs = str("position")?.toDoubleOrNull()?.toLong()?.coerceAtLeast(0) ?: 0L,
        changed = str("changed")?.let { runCatching { java.time.OffsetDateTime.parse(it).toInstant() }.getOrNull() },
        changedBy = str("changedBy"),
    )
}
