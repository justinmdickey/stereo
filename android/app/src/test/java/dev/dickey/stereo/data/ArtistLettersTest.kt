package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Artist
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ArtistLettersTest {
    private fun a(name: String, id: String = name) = Artist(id = id, name = name)

    @Test fun `leading The is ignored for the key and the letter`() {
        assertEquals("beatles", ArtistLetters.sortKey("The Beatles"))
        assertEquals("B", ArtistLetters.letter("the beatles"))
        assertEquals("the", ArtistLetters.sortKey("The"))
        assertEquals("T", ArtistLetters.letter("The"))
        assertEquals("theory of a deadman", ArtistLetters.sortKey("Theory of a Deadman"))
        assertEquals("T", ArtistLetters.letter("Theory of a Deadman"))
    }

    @Test fun `letters fold accents and send digits and symbols to hash`() {
        assertEquals("E", ArtistLetters.letter("Édith Piaf"))
        assertEquals("#", ArtistLetters.letter("2Pac"))
        assertEquals("#", ArtistLetters.letter("***"))
        assertEquals("#", ArtistLetters.letter("東京事変"))
        assertEquals("B", ArtistLetters.letter("(Band)"))
    }

    @Test fun `sorted puts hash last and files The artists by their next word`() {
        val s = ArtistLetters.sorted(listOf(a("2Pac"), a("The Beatles"), a("Air"), a("Beck"), a("Zed")))
        assertEquals(listOf("Air", "The Beatles", "Beck", "Zed", "2Pac"), s.map { it.name })
    }

    @Test fun `entries and first index per letter, with and without headers`() {
        val s = ArtistLetters.sorted(listOf(a("Air"), a("Abba"), a("Beck"), a("2Pac")))
        val plain = ArtistLetters.firstIndexByLetter(ArtistLetters.entries(s, withHeaders = false))
        assertEquals(mapOf("A" to 0, "B" to 2, "#" to 3), plain)
        val headed = ArtistLetters.entries(s, withHeaders = true)
        assertEquals(7, headed.size)
        assertEquals(mapOf("A" to 0, "B" to 3, "#" to 5), ArtistLetters.firstIndexByLetter(headed))
    }

    @Test fun `jump goes to the letter, else the next one with artists, else the last`() {
        val first = mapOf("A" to 0, "D" to 4, "#" to 9)
        assertEquals(4, ArtistLetters.jumpIndex("D", first))
        assertEquals(4, ArtistLetters.jumpIndex("B", first))
        assertEquals(9, ArtistLetters.jumpIndex("Z", first))
        assertEquals(9, ArtistLetters.jumpIndex("#", first))
        assertNull(ArtistLetters.jumpIndex("A", emptyMap()))
        assertEquals(0, ArtistLetters.jumpIndex("A", mapOf("A" to 0)))
        assertEquals(0, ArtistLetters.jumpIndex("Z", mapOf("A" to 0)))
    }

    @Test fun `touch position maps to a letter and clamps`() {
        assertEquals("A", ArtistLetters.letterAt(0f, 270f))
        assertEquals("A", ArtistLetters.letterAt(-20f, 270f))
        assertEquals("B", ArtistLetters.letterAt(10.5f, 270f))
        assertEquals("#", ArtistLetters.letterAt(269f, 270f))
        assertEquals("#", ArtistLetters.letterAt(999f, 270f))
        assertEquals("A", ArtistLetters.letterAt(5f, 0f))
        assertEquals(27, ArtistLetters.LETTERS.size)
    }

    @Test fun `recent artists are distinct, newest first, in the library and capped`() {
        val lib = listOf(a("One", "1"), a("Two", "2"), a("Three", "3"))
        fun album(artistId: String?) = Album(id = "x", name = "x", artistId = artistId)
        val albums = listOf(album("2"), album(null), album("9"), album("1"), album("2"), album("3"))
        assertEquals(listOf("Two", "One", "Three"), ArtistLetters.recentArtists(albums, lib).map { it.name })
        assertEquals(listOf("Two", "One"), ArtistLetters.recentArtists(albums, lib, limit = 2).map { it.name })
        assertEquals(emptyList<Artist>(), ArtistLetters.recentArtists(emptyList(), lib))
    }

    @Test fun `letter strip is 27 equal slots, so each letter's centre maps back to itself`() {
        val h = 540f
        val slot = h / 27
        ArtistLetters.LETTERS.forEachIndexed { i, l ->
            assertEquals(l, ArtistLetters.letterAt(slot * (i + 0.5f), h))
            assertEquals(l, ArtistLetters.letterAt(slot * i + 0.01f, h))
            assertEquals(l, ArtistLetters.letterAt(slot * (i + 1) - 0.01f, h))
        }
    }

    @Test fun `short strips draw every Nth letter with dots between and never drop the ends`() {
        assertEquals(1, ArtistLetters.stride(27 * 16f, 16f))
        assertEquals(1, ArtistLetters.stride(600f, 16f))
        assertEquals(2, ArtistLetters.stride(300f, 16f))
        assertEquals(3, ArtistLetters.stride(150f, 16f))
        assertEquals(1, ArtistLetters.stride(0f, 16f))
        val two = (0 until 27).map { ArtistLetters.slotLabel(it, 2) }
        assertEquals("A", two[0]); assertEquals("\u2022", two[1]); assertEquals("C", two[2])
        assertEquals("#", two[26])
        assertEquals((0 until 27).map { ArtistLetters.LETTERS[it] }, (0 until 27).map { ArtistLetters.slotLabel(it, 1) })
    }

    @Test fun `artist grid is 3 columns on phones and grows on wide screens`() {
        // grid width = screen - 8 start - 36 strip
        assertEquals(3, ArtistLetters.gridColumns(360f - 44f))
        assertEquals(3, ArtistLetters.gridColumns(412f - 44f))
        assertEquals(3, ArtistLetters.gridColumns(240f))
        assertEquals(4, ArtistLetters.gridColumns(480f))
        assertEquals(8, ArtistLetters.gridColumns(900f))
    }
}
