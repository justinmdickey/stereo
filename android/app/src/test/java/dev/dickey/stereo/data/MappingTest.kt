package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Artist
import dev.dickey.stereo.api.ArtistIndex
import dev.dickey.stereo.api.Song
import dev.dickey.stereo.api.SubsonicClient
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class QueueMapperTest {
    private val client = SubsonicClient("https://music.example", "justin", "secret")

    @Test fun `entries carry stream and artwork urls from the client`() {
        val songs = listOf(Song(id = "s1", title = "One", artist = "Band", album = "LP", coverArt = "al-1", duration = 200))
        val e = QueueMapper.entries(songs, fallbackCover = null, client = client).single()
        val stream = e.streamUrl.toHttpUrl()
        assertEquals("/rest/stream", stream.encodedPath)
        assertEquals("s1", stream.queryParameter("id"))
        assertEquals("justin", stream.queryParameter("u"))
        val art = e.artworkUrl!!.toHttpUrl()
        assertEquals("/rest/getCoverArt", art.encodedPath)
        assertEquals("al-1", art.queryParameter("id"))
        assertEquals("512", art.queryParameter("size"))
        assertEquals("One", e.title); assertEquals("Band", e.artist); assertEquals(200, e.durationSec)
    }

    @Test fun `a song without cover uses the album cover, and missing names get placeholders`() {
        val e = QueueMapper.entries(listOf(Song(id = "s2")), fallbackCover = "al-9", client = client).single()
        assertEquals("al-9", e.coverArt)
        assertEquals("Unknown title", e.title); assertEquals("Unknown artist", e.artist)
    }

    @Test fun `no cover anywhere means no artwork url`() {
        assertNull(QueueMapper.entries(listOf(Song(id = "s3")), null, client).single().artworkUrl)
    }

    @Test fun `queue order is the list order`() {
        val songs = (1..3).map { Song(id = "s$it", title = "T$it") }
        assertEquals(listOf("s1", "s2", "s3"), QueueMapper.entries(songs, null, client).map { it.id })
    }
}

class ArtistSectionsTest {
    private fun a(name: String) = Artist(id = name, name = name)

    @Test fun `sections are A to Z with symbols last and empty ones dropped`() {
        val sections = ArtistSections.from(
            listOf(
                ArtistIndex("#", listOf(a("2Pac"))),
                ArtistIndex("B", listOf(a("Beck"), a("Abba"))),
                ArtistIndex("A", listOf(a("Air"))),
                ArtistIndex("C", emptyList()),
            ),
        )
        assertEquals(listOf("A", "B", "#"), sections.map { it.letter })
        assertEquals(listOf("Abba", "Beck"), sections[1].artists.map { it.name })
    }

    @Test fun `initial skips leading punctuation and falls back to a hash`() {
        assertEquals("B", ArtistSections.initial("  (Band)"))
        assertEquals("T", ArtistSections.initial("\"Tubes\""))
        assertEquals("#", ArtistSections.initial("***"))
        assertEquals("É", ArtistSections.initial("édith"))
    }
}

class FormattingTest {
    @Test fun `clock formats minutes and hours`() {
        assertEquals("0:00", TimeFormat.clock(0))
        assertEquals("1:05", TimeFormat.clock(65_000))
        assertEquals("59:59", TimeFormat.clock(3_599_000))
        assertEquals("1:02:05", TimeFormat.clock(3_725_000))
        assertEquals("0:00", TimeFormat.clock(-5))
    }

    @Test fun `progress is clamped and safe for unknown duration`() {
        assertEquals(0.5f, TimeFormat.progress(50, 100), 0.0001f)
        assertEquals(1f, TimeFormat.progress(500, 100), 0.0001f)
        assertEquals(0f, TimeFormat.progress(50, 0), 0.0001f)
    }

    @Test fun `album subtitle joins artist and year`() {
        assertEquals("Band · 1999", Album(id = "1", name = "x", artist = "Band", year = 1999).subtitle())
        assertEquals("Band", Album(id = "1", name = "x", artist = "Band", year = 0).subtitle())
        assertEquals("", Album(id = "1", name = "x").subtitle())
    }

    @Test
    fun `quality label joins type and rate`() {
        assertEquals("FLAC · 44.1 kHz", formatQuality("flac", 44100))
        assertEquals("MP3 · 48 kHz", formatQuality("mp3", 48000))
        assertEquals("FLAC · 44.1 kHz · 1,012 kbps", formatQuality("flac", 44100, 1012))
        assertEquals("MP3 · 320 kbps", formatQuality("mp3", null, 320))
        assertEquals("OPUS", formatQuality("opus", null))
        assertEquals("", formatQuality(null, 0))
    }
}

class AlbumArtIdTest {
    @Test fun `album art id falls back to the album id when coverArt is missing or blank`() {
        assertEquals("al-1", Album(id = "1", name = "A", coverArt = "al-1").artId)
        assertEquals("2", Album(id = "2", name = "B", coverArt = null).artId)
        assertEquals("3", Album(id = "3", name = "C", coverArt = "  ").artId)
        assertEquals("4", Album(id = "4", name = "D", coverArt = "").artId)
    }

    @Test fun `blank song cover falls back to the album cover`() {
        val client = SubsonicClient("https://music.example", "justin", "secret")
        val e = QueueMapper.entries(listOf(Song(id = "s", coverArt = "")), fallbackCover = "9", client = client).single()
        assertEquals("9", e.coverArt)
    }
}
