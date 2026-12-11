package dev.dickey.stereo.api

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// Field names follow the OpenSubsonic docs:
// https://opensubsonic.netlify.app/docs/

@Serializable
data class Artist(
    val id: String,
    val name: String,
    @SerialName("albumCount") val albumCount: Int? = null,
    @SerialName("coverArt") val coverArt: String? = null,
    val musicBrainzId: String? = null,
    /** Timestamp when the artist is a favourite. */
    val starred: String? = null,
    /** Only filled by getArtist. */
    val album: List<Album> = emptyList(),
)

@Serializable
data class ArtistIndex(
    val name: String,
    val artist: List<Artist> = emptyList(),
)

@Serializable
data class Artists(
    val index: List<ArtistIndex> = emptyList(),
)

@Serializable
data class Song(
    val id: String,
    val title: String? = null,
    val artist: String? = null,
    val artistId: String? = null,
    val album: String? = null,
    val albumId: String? = null,
    val track: Int? = null,
    val discNumber: Int? = null,
    val duration: Int? = null,
    @SerialName("coverArt") val coverArt: String? = null,
    /** File extension of the original, e.g. "flac". */
    val suffix: String? = null,
    /** Sampling rate of the original in Hz (OpenSubsonic). */
    val samplingRate: Int? = null,
    /** Bit rate of the original in kbit/s. */
    val bitRate: Int? = null,
    /** OpenSubsonic: timestamp string when the song is a favourite, absent otherwise. */
    val starred: String? = null,
    /** Navidrome: how often the signed-in user played it, and when last (ISO timestamp). Absent when never played. */
    val playCount: Int? = null,
    val played: String? = null,
    val genre: String? = null,
    val year: Int? = null,
    /** OpenSubsonic: ReplayGain values (Navidrome sends it for tagged songs). */
    val replayGain: dev.dickey.stereo.playback.ReplayGain? = null,
)

@Serializable
data class Album(
    val id: String,
    val name: String,
    val artist: String? = null,
    val artistId: String? = null,
    @SerialName("coverArt") val coverArt: String? = null,
    @SerialName("songCount") val songCount: Int? = null,
    val duration: Int? = null,
    val year: Int? = null,
    val genre: String? = null,
    /** OpenSubsonic `genres`: every genre tag of the album (the Genre map reads these). */
    val genres: List<ItemGenre> = emptyList(),
    val playCount: Int? = null,
    val played: String? = null,
    /** ISO timestamp the album was added to the library. */
    val created: String? = null,
    /** Timestamp when the album is a favourite. */
    val starred: String? = null,
    val song: List<Song> = emptyList(),
) {
    /** What the Genre map reads of an album: its artist id and genre tags (a single-genre server falls back to `genre`). */
    fun genreIn(): dev.dickey.stereo.data.GenreMap.AlbumIn {
        val g = genres.map { it.name }.filter { it.isNotBlank() }
        return dev.dickey.stereo.data.GenreMap.AlbumIn(artistId.orEmpty(), if (g.isNotEmpty()) g else listOfNotNull(genre?.takeIf { it.isNotBlank() }))
    }

    /**
     * Cover-art id to request. Navidrome list responses can omit or blank `coverArt`; getCoverArt accepts the album id itself,
     * so fall back to it (songs carry their own ids, which is why Now Playing still showed art).
     */
    val artId: String get() = coverArt?.takeIf { it.isNotBlank() } ?: id
}

@Serializable
data class ItemGenre(val name: String = "")

@Serializable
data class AlbumList(
    val album: List<Album> = emptyList(),
)

/** One entry of getGenres. */
@Serializable
data class Genre(
    val value: String,
    val songCount: Int = 0,
    val albumCount: Int = 0,
)

@Serializable
data class Genres(
    val genre: List<Genre> = emptyList(),
)

/** getRandomSongs / getSongsByGenre. */
@Serializable
data class SongList(
    val song: List<Song> = emptyList(),
)

@Serializable
data class SearchResult(
    val artist: List<Artist> = emptyList(),
    val album: List<Album> = emptyList(),
    val song: List<Song> = emptyList(),
)

@Serializable
data class Playlist(
    val id: String,
    val name: String,
    val comment: String? = null,
    val owner: String? = null,
    @SerialName("songCount") val songCount: Int? = null,
    val duration: Int? = null,
    @SerialName("coverArt") val coverArt: String? = null,
    val entry: List<Song> = emptyList(),
)

@Serializable
data class Playlists(
    val playlist: List<Playlist> = emptyList(),
)

@Serializable
data class ApiError(
    val code: Int,
    val message: String? = null,
)

/** Thrown when the server replies with `status != "ok"`. */
class SubsonicException(
    val code: Int,
    message: String,
) : Exception("Subsonic error $code: $message")
/** The server-side play queue (savePlayQueue / getPlayQueue): what another device was playing. */
data class ServerPlayQueue(
    val entries: List<Song>,
    val currentId: String?,
    val positionMs: Long,
    /** When the server last saved it, and which client did (the `c` name, e.g. "Stereo Desktop"). */
    val changed: java.time.Instant?,
    val changedBy: String?,
)
