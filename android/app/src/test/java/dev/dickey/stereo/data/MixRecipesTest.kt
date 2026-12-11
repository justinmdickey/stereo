package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Song
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

class MixRecipesTest {
    private val now = Instant.parse("2026-12-05T12:00:00Z").toEpochMilli()
    private fun ago(days: Int) = Instant.ofEpochMilli(now - days * 86_400_000L).toString()

    private fun song(id: String, plays: Int? = null, playedDaysAgo: Int? = null, starred: Boolean = false, genre: String? = null) =
        Song(id = id, title = "T$id", artist = "A", playCount = plays, played = playedDaysAgo?.let(::ago), starred = if (starred) "2024-01-01T00:00:00Z" else null, genre = genre)

    private fun album(id: String, genre: String?, year: Int? = null, artistId: String? = null) =
        Album(id = id, name = id, genre = genre, year = year, artistId = artistId, artist = artistId?.let { "Artist $it" })

    @Test fun seedIsStablePerDayAndMixButChangesWithRegen() {
        assertEquals(MixRecipes.seed(20_000, "rediscover"), MixRecipes.seed(20_000, "rediscover"))
        assertNotEquals(MixRecipes.seed(20_000, "rediscover"), MixRecipes.seed(20_001, "rediscover"))
        assertNotEquals(MixRecipes.seed(20_000, "rediscover"), MixRecipes.seed(20_000, "deepcuts"))
        assertNotEquals(MixRecipes.seed(20_000, "rediscover"), MixRecipes.seed(20_000, "rediscover", regen = 1))
    }

    @Test fun parseMillisHandlesNeverAndGarbage() {
        assertNull(MixRecipes.parseMillis(null))
        assertNull(MixRecipes.parseMillis("0001-01-01T00:00:00Z"))
        assertNull(MixRecipes.parseMillis("yesterday"))
        assertEquals(Instant.parse("2024-05-01T10:00:00Z").toEpochMilli(), MixRecipes.parseMillis("2024-05-01T10:00:00Z"))
        assertTrue(MixRecipes.parseMillis("2024-05-01T10:00:00.123456789Z")!! > 0)
    }

    @Test fun playedAgoWording() {
        fun text(days: Int) = MixRecipes.playedAgo(now, now - days * 86_400_000L)
        assertEquals("last played 5 days ago", text(5))
        assertEquals("last played 3 weeks ago", text(21))
        assertEquals("last played 14 months ago", text(14 * 30 + 3))
        assertEquals("last played 2 years ago", text(2 * 365 + 10))
    }

    @Test fun rediscoverTakesStarredAndStaleOnly() {
        val starred = listOf(song("s1", starred = true), song("s2", plays = 42, playedDaysAgo = 3, starred = true))
        val frequent = listOf(
            song("old", plays = 9, playedDaysAgo = 420),      // stale: in
            song("fresh", plays = 9, playedDaysAgo = 10),     // played lately: out
            song("never", plays = null),                      // never played: out
            song("s1", plays = 5, playedDaysAgo = 400),       // already starred: once
        )
        val mix = MixRecipes.rediscover(starred, frequent, now, seed = 1)
        assertEquals(setOf("s1", "s2", "old"), mix.map { it.song.id }.toSet())
        assertEquals(3, mix.size)
        val why = mix.associate { it.song.id to it.why }
        assertEquals("★ starred", why["s1"])
        assertEquals("★ starred, 42 plays", why["s2"])
        assertEquals("last played 14 months ago", why["old"])
    }

    @Test fun rediscoverIsCappedAndDeterministic() {
        val starred = (1..80).map { song("s$it", starred = true) }
        val a = MixRecipes.rediscover(starred, emptyList(), now, seed = 7).map { it.song.id }
        assertEquals(MixRecipes.MAX, a.size)
        assertEquals(a, MixRecipes.rediscover(starred, emptyList(), now, seed = 7).map { it.song.id })
        assertNotEquals(a, MixRecipes.rediscover(starred, emptyList(), now, seed = 8).map { it.song.id })
    }

    @Test fun deepCutsAndNewToYouKeepOnlyUnplayed() {
        val songs = listOf(song("a", plays = 0), song("b"), song("c", plays = 4), song("a"))
        val deep = MixRecipes.deepCuts(songs, 3)
        assertEquals(setOf("a", "b"), deep.map { it.song.id }.toSet())
        assertTrue(deep.all { it.why == "never played" })
        assertEquals(setOf("a", "b"), MixRecipes.newToYou(songs, 3).map { it.song.id }.toSet())
    }

    @Test fun onRepeatSortsByPlayCountAndSkipsUnplayed() {
        val songs = listOf(song("low", plays = 2), song("top", plays = 30), song("zero"), song("mid", plays = 9), song("top", plays = 30))
        val mix = MixRecipes.onRepeat(songs, 1)
        assertEquals(listOf("top", "mid", "low"), mix.map { it.song.id })
        assertEquals("30 plays", mix.first().why)
        assertEquals("2 plays", mix.last().why)
        assertEquals(2, MixRecipes.onRepeat(songs, 1, max = 2).size)
    }

    @Test fun timeMachineLabelsSongs() {
        val mix = MixRecipes.timeMachine(listOf(song("a", starred = true), song("b", plays = 1), song("c")), 2016, 5)
        val why = mix.associate { it.song.id to it.why }
        assertEquals("★ starred", why["a"])
        assertEquals("1 play", why["b"])
        assertEquals("from 2016", why["c"])
    }

    @Test fun genreMixBlendsOwnAndRandomWithoutDuplicates() {
        val random = (1..60).map { song("r$it", genre = "Emo") }
        val own = (1..10).map { song("m$it", plays = it) } + song("r1")
        val mix = MixRecipes.genreMix("Emo", random, own, seed = 11)
        val ids = mix.map { it.song.id }
        assertEquals(40, ids.size)
        assertEquals(ids.size, ids.toSet().size)
        assertTrue("own songs are included", ids.any { it.startsWith("m") })
        assertTrue(mix.first { it.song.id.startsWith("m") }.why.let { it.endsWith("plays") || it.endsWith("play") })
        assertEquals(ids, MixRecipes.genreMix("Emo", random, own, seed = 11).map { it.song.id })
    }

    @Test fun genreMixWithNothingIsEmpty() {
        assertTrue(MixRecipes.genreMix("Emo", emptyList(), emptyList(), 1).isEmpty())
    }

    @Test fun topGenresCountsAlbumsCaseInsensitively() {
        val albums = listOf(
            album("1", "Indie rock"), album("2", "indie rock"), album("3", "Emo"), album("4", "Country"),
            album("5", "Emo"), album("6", "Pop"), album("7", null), album("8", " "),
        )
        assertEquals(listOf("emo", "indie rock", "country"), MixRecipes.topGenres(albums, 3).map { it.lowercase() })
        assertEquals(2, MixRecipes.topGenres(albums, 2).size)
        assertTrue(MixRecipes.topGenres(emptyList(), 3).isEmpty())
    }

    @Test fun pickYearUsesYearsOfTheAlbumsAndIsSeeded() {
        val albums = listOf(album("1", "x", 2016), album("2", "x", 2005), album("3", "x", null), album("4", "x", 0))
        val y = MixRecipes.pickYear(albums, 42)
        assertTrue(y == 2016 || y == 2005)
        assertEquals(y, MixRecipes.pickYear(albums, 42))
        assertNull(MixRecipes.pickYear(listOf(album("1", "x")), 1))
    }

    @Test fun durationFormatting() {
        assertEquals("48 min", MixRecipes.duration(48 * 60))
        assertEquals("3 h 12 min", MixRecipes.duration(3 * 3600 + 12 * 60))
        assertEquals("0 min", MixRecipes.duration(0))
    }

    @Test fun swatchesAreStablePerName() {
        assertEquals(Swatches.forKey("Indie folk"), Swatches.forKey("indie FOLK"))
        assertTrue(Swatches.forKey("Anything") in Swatches.palette)
        assertTrue(Swatches.palette.all { it.bg != it.fg })
    }

    @Test fun genreInsights() {
        val albums = listOf(
            album("1", "x", artistId = "p"), album("2", "x", artistId = "p"), album("3", "x", artistId = "f"),
            album("4", "x", artistId = null),
        )
        val top = GenreInsights.topArtists(albums)
        assertEquals(listOf("p", "f"), top.map { it.id })
        assertEquals(2, top.first().albumCount)
        assertEquals(1, GenreInsights.topArtists(albums, 1).size)
        val played = GenreInsights.mostPlayed(listOf(song("a", plays = 3), song("b"), song("c", plays = 8)))
        assertEquals(listOf("c", "a"), played.map { it.id })
        assertFalse(played.any { it.id == "b" })
    }

    @Test fun albumPagingRules() {
        assertTrue(AlbumPaging.shouldLoadMore(lastVisible = 35, loaded = 40, loading = false, end = false))
        assertFalse(AlbumPaging.shouldLoadMore(lastVisible = 10, loaded = 40, loading = false, end = false))
        assertFalse(AlbumPaging.shouldLoadMore(lastVisible = 39, loaded = 40, loading = true, end = false))
        assertFalse(AlbumPaging.shouldLoadMore(lastVisible = 39, loaded = 40, loading = false, end = true))
        assertFalse(AlbumPaging.shouldLoadMore(lastVisible = 0, loaded = 0, loading = false, end = false))
        assertEquals("40+ albums", AlbumPaging.countText(40, end = false))
        assertEquals("57 albums", AlbumPaging.countText(57, end = true))
        assertEquals(3000, AlbumSort.YEAR.fromYear)
        assertNull(AlbumSort.AZ.fromYear)
    }
}
