package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Artist
import dev.dickey.stereo.ui.artists.newestFirst
import dev.dickey.stereo.ui.artists.titleKey
import java.util.Locale

/** One album's worldwide ListenBrainz listens, as the radio backend reports them for the whole library. */
data class LibraryAlbumListens(val artist: String, val name: String, val listens: Long)

/** Library-wide listens: per artist, and per (artist, album). */
data class LibraryPopularity(
    val artists: Map<String, Long> = emptyMap(),
    val albums: List<LibraryAlbumListens> = emptyList(),
)

/** How the Library → Artists list is ordered. */
enum class ArtistListSort(val label: String) {
    AZ("A–Z"), POPULAR("Most popular"), MOST_ALBUMS("Most albums"),
}

object Popularity {
    private fun artistKey(name: String) = name.trim().lowercase()

    /** Compact count: 950 → "950", 12_300 → "12.3K", 1_811_244 → "1.8M". */
    fun compact(n: Long): String {
        fun scaled(v: Double, unit: String): String {
            val s = String.format(Locale.US, "%.1f", v)
            return (if (s.endsWith(".0")) s.dropLast(2) else s) + unit
        }
        return when {
            n < 1_000 -> n.toString()
            n < 1_000_000 -> scaled(n / 1_000.0, "K").let { if (it.startsWith("1000")) "1M" else it }
            n < 1_000_000_000 -> scaled(n / 1_000_000.0, "M")
            else -> scaled(n / 1_000_000_000.0, "B")
        }
    }

    /** Ranked artists first (most listens first), unranked after, A–Z. */
    fun sortArtists(artists: List<Artist>, sort: ArtistListSort, popularity: LibraryPopularity?): List<Artist> {
        val byName = compareBy<Artist> { it.name.lowercase() }
        return when (sort) {
            ArtistListSort.AZ -> artists.sortedWith(byName)
            ArtistListSort.MOST_ALBUMS -> artists.sortedWith(compareByDescending<Artist> { it.albumCount ?: 0 }.then(byName))
            ArtistListSort.POPULAR -> {
                val listens = popularity?.artists.orEmpty().entries.associate { artistKey(it.key) to it.value }
                artists.sortedWith(compareByDescending<Artist> { listens[artistKey(it.name)] ?: -1L }.then(byName))
            }
        }
    }

    fun artistListens(artist: Artist, popularity: LibraryPopularity?): Long? =
        popularity?.artists?.entries?.firstOrNull { artistKey(it.key) == artistKey(artist.name) }?.value

    private fun albumKey(artist: String?, name: String) = artistKey(artist.orEmpty()) + "\u0000" + titleKey(name)

    /** Albums ListenBrainz knows, most listens first; the rest after them, newest year first. */
    fun sortAlbums(albums: List<Album>, popularity: LibraryPopularity?): List<Album> {
        val listens = HashMap<String, Long>()
        popularity?.albums?.forEach { listens.merge(albumKey(it.artist, it.name), it.listens, ::maxOf) }
        val (known, unknown) = albums.partition { albumKey(it.artist, it.name) in listens }
        return known.sortedByDescending { listens[albumKey(it.artist, it.name)] } + unknown.newestFirst()
    }
}

fun dev.dickey.stereo.radio.LibraryPopularityResponse.toPopularity() =
    LibraryPopularity(artists, albums.map { LibraryAlbumListens(it.artist, it.name, it.listens) })
