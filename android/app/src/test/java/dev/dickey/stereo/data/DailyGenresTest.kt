package dev.dickey.stereo.data

import dev.dickey.stereo.api.Genre
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DailyGenresTest {
    private fun lib(vararg g: Pair<String, Int>) = g.map { Genre(it.first, it.second, it.second / 10) }

    /** A cleaned-genre store: each raw tag -> (canonical key, label, family). */
    private fun store(vararg rows: Triple<String, String, String>): GenreStore {
        val canon = rows.associate { (_, key, fam) -> key to CleanCanon(label = key.replaceFirstChar { it.uppercase() }, family = fam, albums = 1, songs = 1) }
        val raw = rows.associate { (tag, key, _) -> tag to CleanRaw(listOf(key)) }
        return GenreStore(version = 1.0, raw = raw, canon = canon)
    }

    @Test fun `punk and punk rock become one mix that draws from both tags`() {
        val history = listOf("Country", "punk", "punk rock", "Punk Rock", "punk")
        val picks = DailyGenres.pick(history, lib("Country" to 500, "punk" to 300, "punk rock" to 200), null, seed = 1)
        assertEquals(2, picks.size)
        val punk = picks.single { it.label.equals("punk", true) }
        assertEquals(setOf("punk", "punk rock"), punk.tags.map { it.lowercase() }.toSet())
    }

    @Test fun `case ampersand and hyphens do not make a second mix`() {
        val history = listOf("Drum & Bass", "drum and bass", "Hip-Hop", "hip hop")
        val picks = DailyGenres.pick(history, emptyList(), null, seed = 1)
        assertEquals(2, picks.size)
        assertEquals(setOf("drum bass", "hip hop"), picks.map { GenreMap.tokens(it.label).joinToString(" ") }.toSet())
    }

    @Test fun `a cleaned store merges raw tags to one canonical genre`() {
        val s = store(Triple("Hip-Hop", "hip hop", "Hip-Hop"), Triple("Rap", "hip hop", "Hip-Hop"), Triple("Folk", "folk", "Folk"))
        val picks = DailyGenres.pick(listOf("Hip-Hop", "Rap", "Folk"), lib("Hip-Hop" to 100, "Rap" to 90, "Folk" to 80), s, seed = 1)
        assertEquals(listOf("Hip hop", "Folk"), picks.map { it.label })
        assertEquals(setOf("Hip-Hop", "Rap"), picks[0].tags.toSet())
    }

    @Test fun `at most two mixes per family from history, then library genres fill the rest`() {
        val s = store(
            Triple("a", "a", "Rock"), Triple("b", "b", "Rock"), Triple("c", "c", "Rock"), Triple("d", "d", "Rock"),
            Triple("jazz", "jazz", "Jazz"), Triple("folk", "folk", "Folk"), Triple("trance", "trance", "Electronic"), Triple("tiny", "tiny", "Soul"),
        )
        val history = List(9) { "a" } + List(8) { "b" } + List(7) { "c" } + List(6) { "d" } + List(2) { "jazz" }
        val library = lib("a" to 90, "b" to 90, "c" to 90, "d" to 90, "jazz" to 90, "folk" to 60, "trance" to 45, "tiny" to 12)
        val picks = DailyGenres.pick(history, library, s, seed = 7)
        // a, b (Rock is then full: c and d stay out), jazz, then folk and trance; tiny has too few songs
        assertEquals(5, picks.size)
        assertTrue(picks.groupingBy { it.family }.eachCount().values.all { it <= DailyGenres.PER_FAMILY })
        // history: a, b (Rock cap), jazz; then the unplayed ones with enough songs; "tiny" (12 songs) is too small
        assertEquals(listOf("A", "B", "Jazz"), picks.take(3).map { it.label })
        assertEquals(setOf("Folk", "Trance"), picks.drop(3).map { it.label }.toSet())
        assertTrue(picks.none { it.label in setOf("Tiny", "C", "D") })
    }

    @Test fun `fill prefers a family that has no mix yet and is stable for the day`() {
        val s = store(
            Triple("a", "a", "Rock"), Triple("b", "b", "Rock"),
            Triple("c", "c", "Rock"), Triple("jazz", "jazz", "Jazz"), Triple("soul", "soul", "Soul"), Triple("blues", "blues", "Blues"),
        )
        val library = lib("a" to 99, "b" to 99, "c" to 99, "jazz" to 99, "soul" to 99, "blues" to 99)
        val first = DailyGenres.pick(listOf("a", "b"), library, s, seed = 42)
        assertEquals(first, DailyGenres.pick(listOf("a", "b"), library, s, seed = 42))
        // Rock is full (a, b): c never shows up while other families remain
        assertEquals(setOf("A", "B", "Jazz", "Soul", "Blues"), first.map { it.label }.toSet())
    }

    @Test fun `empty history falls back to the library and a small library gives fewer mixes`() {
        val picks = DailyGenres.pick(emptyList(), lib("Folk" to 300, "Jazz" to 120, "Tiny" to 10), null, seed = 3)
        assertEquals(setOf("Folk", "Jazz"), picks.map { it.label }.toSet())
        assertEquals(emptyList<DailyPick>(), DailyGenres.pick(emptyList(), emptyList(), null, seed = 3))
    }

    @Test fun `junk tags never become a mix`() {
        val picks = DailyGenres.pick(listOf("Other", "12345", "Blues"), lib("Other" to 900), null, seed = 1)
        assertEquals(listOf("Blues"), picks.map { it.label })
    }

    @Test fun `six daily mixes get six different swatches`() {
        val sw = (1..6).map { MixRepository.dailyInfo(it, "x").swatch }
        assertEquals(6, sw.distinct().size)
        assertEquals(sw[0], MixRepository.dailyInfo(7, "x").swatch)
    }
}
