package dev.dickey.stereo.download

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Playlist
import dev.dickey.stereo.api.Song
import kotlinx.coroutines.CancellationException

/** Pinned playlists and albums rebuilt from the database, for when the server cannot be reached. Only downloaded songs show. */
class OfflineLibrary(private val dao: DownloadDao) {
    suspend fun playlists(): List<Playlist> =
        dao.pins().filter { it.kind == Pin.PLAYLIST }.sortedBy { it.name.lowercase() }.map { playlist(it) }

    suspend fun playlist(id: String): Playlist? = dao.pin(Pin.PLAYLIST, id)?.let { playlist(it) }

    suspend fun album(id: String): Album? {
        val pin = dao.pin(Pin.ALBUM, id) ?: return null
        val songs = dao.songsOf(pin.kind, pin.refId).map { it.toSong() }
        return Album(
            id = pin.refId, name = pin.name, artist = pin.artist, coverArt = pin.coverArt, year = pin.year,
            songCount = songs.size, duration = songs.sumOf { it.duration ?: 0 }, song = songs,
        )
    }

    private suspend fun playlist(pin: Pin): Playlist {
        val songs = dao.songsOf(pin.kind, pin.refId).map { it.toSong() }
        return Playlist(
            id = pin.refId, name = pin.name, coverArt = pin.coverArt, songCount = songs.size,
            duration = songs.sumOf { it.duration ?: 0 }, entry = songs,
        )
    }
}

fun DownloadedSong.toSong() = Song(
    id = songId, title = title, artist = artist, album = album, duration = durationSec, coverArt = coverArt,
)

/** Runs [online]; if that fails for any reason (server down, no network) falls back to [offline], or rethrows when there is nothing local. */
suspend fun <T> withOfflineFallback(offline: suspend () -> T?, online: suspend () -> T): T = try {
    online()
} catch (e: CancellationException) {
    throw e
} catch (e: Exception) {
    offline() ?: throw e
}
