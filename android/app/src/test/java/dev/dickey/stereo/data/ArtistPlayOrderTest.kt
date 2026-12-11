package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Song
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ArtistPlayOrderTest {
    @Test
    fun oldestAlbumFirstUndatedLast() {
        val albums = listOf(
            Album(id = "a", name = "Debut", year = 1999),
            Album(id = "b", name = "Unknown"),
            Album(id = "c", name = "Latest", year = 2024),
            Album(id = "d", name = "Middle", year = 2010),
            Album(id = "e", name = "Zero", year = 0),
        )
        assertEquals(listOf("a", "d", "c", "b", "e"), SongIds.playOrder(albums).map { it.id })
    }

    @Test
    fun sameYearFallsBackToNameIgnoringCase() {
        val albums = listOf(
            Album(id = "z", name = "zeta", year = 2020),
            Album(id = "a", name = "Alpha", year = 2020),
        )
        assertEquals(listOf("a", "z"), SongIds.playOrder(albums).map { it.id })
    }

    @Test
    fun emptyStaysEmpty() {
        assertEquals(emptyList<Album>(), SongIds.playOrder(emptyList()))
    }

    @Test
    fun songsGoByDiscThenTrack() {
        val songs = listOf(
            Song(id = "d2t1", discNumber = 2, track = 1),
            Song(id = "d1t2", discNumber = 1, track = 2),
            Song(id = "d1t1", discNumber = 1, track = 1),
            Song(id = "nodisc3", track = 3),
            Song(id = "notrack", discNumber = 1),
        )
        assertEquals(listOf("d1t1", "d1t2", "nodisc3", "notrack", "d2t1"), SongIds.songOrder(songs).map { it.id })
    }

    @Test
    fun favouriteStarsAllUnlessAllAreStarred() {
        assertTrue(shouldStar(listOf(true, false)))
        assertTrue(shouldStar(listOf(false)))
        assertFalse(shouldStar(listOf(true, true)))
        assertFalse(shouldStar(emptyList()))
    }
}
