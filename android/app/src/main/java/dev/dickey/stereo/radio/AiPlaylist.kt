package dev.dickey.stereo.radio

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// AI playlists: shared contract in docs/design.md ("AI playlists (shared)"). Field names match the server exactly.

/** One song of a draft. [reason] is the model's short line for why it is there. */
@Serializable
data class DraftSong(
    val id: String,
    val title: String = "",
    val artist: String = "",
    val album: String? = null,
    @SerialName("coverArt") val coverArt: String? = null,
    @SerialName("durationSec") val durationSec: Int? = null,
    val reason: String? = null,
)

/** `POST /v1/playlists/draft` answer. [source] is "llm" or "fallback"; [warning] is one short line or null. */
@Serializable
data class DraftResponse(
    val title: String = "",
    val source: String = "llm",
    val warning: String? = null,
    @SerialName("totalSec") val totalSec: Int = 0,
    val songs: List<DraftSong> = emptyList(),
)

/** How long the playlist should be: songs or minutes, never both. */
sealed class DraftLength {
    data class Songs(val n: Int) : DraftLength()
    data class Minutes(val n: Int) : DraftLength()
}

/**
 * The user's own OpenAI-compatible endpoint for AI playlists. [toString] never shows the key, so logging or a crash
 * report cannot leak it.
 */
data class AiEndpoint(val baseUrl: String, val model: String, val apiKey: String) {
    val isComplete: Boolean get() = baseUrl.isNotBlank() && model.isNotBlank()
    override fun toString() = "AiEndpoint(baseUrl=$baseUrl, model=$model, apiKey=***)"
}

/** Body of the draft request. [subsonic] is the {u,t,s} block. [llm] is sent only when a custom endpoint is chosen. */
fun buildDraftBody(
    prompt: String,
    length: DraftLength,
    seedSongId: String?,
    excludeIds: List<String>,
    llm: AiEndpoint?,
    subsonic: JsonObject,
): JsonObject = buildJsonObject {
    if (prompt.isNotBlank()) put("prompt", JsonPrimitive(prompt.trim()))
    put("length", buildJsonObject {
        when (length) {
            is DraftLength.Songs -> put("songs", JsonPrimitive(length.n))
            is DraftLength.Minutes -> put("minutes", JsonPrimitive(length.n))
        }
    })
    if (seedSongId != null) put("seed", buildJsonObject { put("song_id", JsonPrimitive(seedSongId)) })
    if (excludeIds.isNotEmpty()) put("exclude_ids", JsonArray(excludeIds.map { JsonPrimitive(it) }))
    if (llm != null) put("llm", buildJsonObject {
        put("base_url", JsonPrimitive(llm.baseUrl.trim()))
        put("model", JsonPrimitive(llm.model.trim()))
        put("api_key", JsonPrimitive(llm.apiKey))
    })
    put("subsonic", subsonic)
}

/** The draft the user is editing. Pure list edits; the draft is never written anywhere until Save. */
object DraftOps {
    fun remove(songs: List<DraftSong>, index: Int): List<DraftSong> =
        if (index !in songs.indices) songs else songs.toMutableList().also { it.removeAt(index) }

    /** Moves the song at [from] by [delta] positions (-1 up, +1 down); out-of-range moves change nothing. */
    fun move(songs: List<DraftSong>, from: Int, delta: Int): List<DraftSong> {
        val to = from + delta
        if (from !in songs.indices || to !in songs.indices) return songs
        return songs.toMutableList().also { val s = it.removeAt(from); it.add(to, s) }
    }

    fun totalSec(songs: List<DraftSong>): Int = songs.sumOf { it.durationSec ?: 0 }

    /** "24 songs, 1 h 32 min" */
    fun summary(songs: List<DraftSong>): String {
        val secs = totalSec(songs)
        val n = songs.size
        val count = "$n song" + if (n == 1) "" else "s"
        if (secs <= 0) return count
        val mins = (secs + 30) / 60
        val time = if (mins >= 60) "${mins / 60} h ${mins % 60} min" else "$mins min"
        return "$count, $time"
    }
}
