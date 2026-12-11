package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Artist
import org.junit.Assert.assertEquals
import org.junit.Test

class PopularityTest {
    @Test
    fun compactNumbers() {
        assertEquals("0", Popularity.compact(0))
        assertEquals("950", Popularity.compact(950))
        assertEquals("1K", Popularity.compact(1_000))
        assertEquals("12.3K", Popularity.compact(12_300))
        assertEquals("999.9K", Popularity.compact(999_900))
        assertEquals("1M", Popularity.compact(999_999))
        assertEquals("1.8M", Popularity.compact(1_811_244))
        assertEquals("2.5B", Popularity.compact(2_500_000_000))
    }

    private val artists = listOf(
        Artist(id = "1", name = "Bravo", albumCount = 2),
        Artist(id = "2", name = "alpha", albumCount = 9),
        Artist(id = "3", name = "Charlie", albumCount = 9),
        Artist(id = "4", name = "Delta"),
    )

    @Test
    fun artistSorts() {
        val pop = LibraryPopularity(artists = mapOf("Charlie" to 500L, "BRAVO" to 9_000L))
        fun ids(sort: ArtistListSort, p: LibraryPopularity? = pop) = Popularity.sortArtists(artists, sort, p).map { it.id }
        assertEquals(listOf("2", "1", "3", "4"), ids(ArtistListSort.AZ))
        assertEquals(listOf("2", "3", "1", "4"), ids(ArtistListSort.MOST_ALBUMS))
        // Ranked first, then the unknown ones A-Z.
        assertEquals(listOf("1", "3", "2", "4"), ids(ArtistListSort.POPULAR))
        // No data (radio call failed): plain A-Z.
        assertEquals(listOf("2", "1", "3", "4"), ids(ArtistListSort.POPULAR, null))
    }

    @Test
    fun albumsRankedThenNewestFirst() {
        val albums = listOf(
            Album(id = "a", name = "Charmer (Deluxe Edition)", artist = "Tigers Jaw", year = 2014),
            Album(id = "b", name = "Unknown Old", artist = "Tigers Jaw", year = 2001),
            Album(id = "c", name = "Unknown New", artist = "Other", year = 2020),
            Album(id = "d", name = "Hit", artist = "Other", year = 1999),
        )
        val pop = LibraryPopularity(
            albums = listOf(
                LibraryAlbumListens("tigers jaw", "Charmer", 123),
                LibraryAlbumListens("Other", "Hit", 5_000),
                LibraryAlbumListens("Someone", "Unknown New", 1_000_000),
            ),
        )
        assertEquals(listOf("d", "a", "c", "b"), Popularity.sortAlbums(albums, pop).map { it.id })
        assertEquals(listOf("c", "a", "b", "d"), Popularity.sortAlbums(albums, null).map { it.id })
    }
}
