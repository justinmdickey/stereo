package dev.dickey.stereo.ui

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.ui.artists.AlbumSort
import dev.dickey.stereo.ui.artists.newestFirst
import dev.dickey.stereo.ui.artists.popularityByTitle
import dev.dickey.stereo.ui.artists.sortedFor
import org.junit.Assert.assertEquals
import org.junit.Test

class AlbumSortTest {
    @Test
    fun newestFirstUndatedLast() {
        val albums = listOf(
            Album(id = "a", name = "Old", year = 2001),
            Album(id = "b", name = "Undated"),
            Album(id = "c", name = "New", year = 2024),
            Album(id = "d", name = "Also 2024", year = 2024),
        )
        assertEquals(listOf("d", "c", "a", "b"), albums.newestFirst().map { it.id })
    }

    @Test
    fun eachSortOrdersAsLabelled() {
        val albums = listOf(
            Album(id = "a", name = "Bravo", year = 2001, playCount = 40, created = "2025-01-02T10:00:00Z"),
            Album(id = "b", name = "alpha", playCount = 3, created = "2026-11-30T09:00:00Z"),
            Album(id = "c", name = "Charlie", year = 2024),
        )
        fun ids(sort: AlbumSort) = albums.sortedFor(sort).map { it.id }
        assertEquals(listOf("c", "a", "b"), ids(AlbumSort.NEWEST))
        assertEquals(listOf("a", "c", "b"), ids(AlbumSort.OLDEST))
        assertEquals(listOf("a", "b", "c"), ids(AlbumSort.MOST_PLAYED))
        assertEquals(listOf("b", "a", "c"), ids(AlbumSort.RECENTLY_ADDED))
        assertEquals(listOf("b", "a", "c"), ids(AlbumSort.NAME))
    }

    @Test
    fun mostPopularMatchesTitlesLooselyAndKeepsUnknownsNewestFirst() {
        val albums = listOf(
            Album(id = "a", name = "Two Worlds", year = 2008),
            Album(id = "b", name = "Tigers Jaw (Deluxe Edition)", year = 2010),
            Album(id = "c", name = "Rarities", year = 2019),
            Album(id = "d", name = "how i'm feeling now", year = 2020),
            Album(id = "e", name = "Demos", year = 2005),
        )
        val listens = popularityByTitle(listOf("Tigers Jaw" to 781_595L, "Two Worlds" to 414_359L, "how i’m feeling now" to 360_212L))
        assertEquals(listOf("b", "a", "d", "c", "e"), albums.sortedFor(AlbumSort.POPULAR, listens).map { it.id })
        // Before the counts arrive it falls back to newest first.
        assertEquals(albums.newestFirst().map { it.id }, albums.sortedFor(AlbumSort.POPULAR).map { it.id })
    }
}
