package dev.dickey.stereo.playback

import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.data.QueueEntry
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.File

/**
 * What was playing, saved so it survives app restarts and updates: the queue, the current song, the position in it,
 * shuffle/repeat, and where it was started from. Stream and cover URLs are NOT saved: they carry an auth token, so
 * they're rebuilt from the song ids with the signed-in client on restore.
 */
@Serializable
data class SavedQueue(
    /** "serverUrl|username": a queue is only restored for the account that made it. */
    val account: String,
    val entries: List<SavedEntry>,
    val index: Int,
    val positionMs: Long,
    val shuffle: Boolean = false,
    val repeatMode: Int = 0,
    val sourceKind: String = "album",
    val sourceName: String? = null,
)

@Serializable
data class SavedEntry(
    val id: String,
    val title: String,
    val artist: String,
    val album: String? = null,
    val albumId: String? = null,
    val coverArt: String? = null,
    val durationSec: Int? = null,
    val suffix: String? = null,
    val samplingRate: Int? = null,
    val starred: Boolean = false,
    val artistId: String? = null,
    val bitRate: Int? = null,
    val replayGain: ReplayGain? = null,
)

fun QueueEntry.toSaved() = SavedEntry(id, title, artist, album, albumId, coverArt, durationSec, suffix, samplingRate, starred, artistId, bitRate, replayGain)

fun SavedEntry.toEntry(client: SubsonicClient) = QueueEntry(
    id = id,
    title = title,
    artist = artist,
    album = album,
    coverArt = coverArt,
    durationSec = durationSec,
    streamUrl = client.streamUrl(id),
    artworkUrl = coverArt?.let { client.coverArtUrl(it, 512) },
    albumId = albumId,
    suffix = suffix,
    samplingRate = samplingRate,
    starred = starred,
    artistId = artistId,
    bitRate = bitRate,
    replayGain = replayGain,
)

fun PlaySource.kind(): String = when (this) {
    PlaySource.Album -> "album"
    is PlaySource.Playlist -> "playlist"
    PlaySource.Search -> "search"
    is PlaySource.Mix -> "mix"
    is PlaySource.Radio -> "radio"
    is PlaySource.Artist -> "artist"
}

/** The name a source carries, when it has one (playlist, mix). */
fun PlaySource.savedName(): String? = when (this) {
    is PlaySource.Playlist -> name
    is PlaySource.Mix -> name
    is PlaySource.Radio -> name
    is PlaySource.Artist -> name
    else -> null
}

fun playSource(kind: String, name: String?): PlaySource = when (kind) {
    "playlist" -> PlaySource.Playlist(name.orEmpty())
    "search" -> PlaySource.Search
    "mix" -> PlaySource.Mix(name.orEmpty())
    "radio" -> PlaySource.Radio(name.orEmpty())
    "artist" -> PlaySource.Artist(name.orEmpty())
    else -> PlaySource.Album
}

/** One small JSON file, written atomically (temp file + rename) so a kill mid-write never leaves a broken queue. */
class QueueStore(private val file: File) {
    private val json = Json { ignoreUnknownKeys = true }

    fun load(): SavedQueue? = runCatching { json.decodeFromString(SavedQueue.serializer(), file.readText()) }.getOrNull()
        ?.takeIf { it.entries.isNotEmpty() }

    @Synchronized
    fun save(queue: SavedQueue) {
        runCatching {
            file.parentFile?.mkdirs()
            val tmp = File(file.path + ".tmp")
            tmp.writeText(json.encodeToString(SavedQueue.serializer(), queue))
            if (!tmp.renameTo(file)) { file.delete(); tmp.renameTo(file) }
        }
    }

    @Synchronized
    fun clear() { file.delete() }
}
