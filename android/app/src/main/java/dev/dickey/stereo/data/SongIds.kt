package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Song
import dev.dickey.stereo.api.SubsonicClient
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope

/** Song ids (and songs) for "add the whole album / artist to a playlist or the queue", in album and track order. */
object SongIds {
    suspend fun album(client: SubsonicClient, albumId: String): List<String> = albumSongs(client, albumId).map { it.id }

    suspend fun albumSongs(client: SubsonicClient, albumId: String): List<Song> = songOrder(client.getAlbum(albumId).song)

    /** Several albums, in the order given. */
    suspend fun albums(client: SubsonicClient, albumIds: List<String>): List<String> = albumsSongs(client, albumIds).map { it.id }

    suspend fun albumsSongs(client: SubsonicClient, albumIds: List<String>): List<Song> = coroutineScope {
        albumIds.map { async { albumSongs(client, it) } }.awaitAll().flatten()
    }

    suspend fun artist(client: SubsonicClient, artistId: String): List<String> = artistSongs(client, artistId).map { it.id }

    /** Albums in play order for a whole artist: oldest year first, undated last, ties by name (case-insensitive). */
    fun playOrder(albums: List<Album>): List<Album> =
        albums.sortedWith(compareBy<Album> { it.year?.takeIf { y -> y > 0 } ?: Int.MAX_VALUE }.thenBy { it.name.lowercase() })

    /** An album's songs in disc, then track order; a missing disc counts as 1, a missing track as last (stable). */
    fun songOrder(songs: List<Song>): List<Song> =
        songs.sortedWith(compareBy<Song> { it.discNumber?.takeIf { d -> d > 0 } ?: 1 }.thenBy { it.track?.takeIf { t -> t > 0 } ?: Int.MAX_VALUE })

    /** Every song by the artist for Play/Shuffle and the queue: albums oldest first (see [playOrder]), tracks in disc/track order. */
    suspend fun artistPlaySongs(client: SubsonicClient, albums: List<Album>): List<Song> =
        albumsSongs(client, playOrder(albums).map { it.id })

    suspend fun artistSongs(client: SubsonicClient, artistId: String): List<Song> = coroutineScope {
        artistPlaySongs(client, client.getArtist(artistId).album)
    }

    /** Several artists' songs, each artist's catalogue in [artistPlaySongs] order, the artists in the order given. */
    suspend fun artistsSongs(client: SubsonicClient, artistIds: List<String>): List<Song> = coroutineScope {
        artistIds.map { async { artistSongs(client, it) } }.awaitAll().flatten()
    }
}
