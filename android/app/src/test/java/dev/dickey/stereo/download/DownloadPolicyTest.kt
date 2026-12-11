package dev.dickey.stereo.download

import dev.dickey.stereo.api.SubsonicClient
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class KeepAndDeleteTest {
    @Test fun `a song nothing references is an orphan`() {
        assertEquals(setOf("c"), DownloadPolicy.orphans(downloaded = listOf("a", "b", "c"), referenced = listOf("a", "b")))
    }

    @Test fun `a song shared by two pins stays when one pin goes`() {
        // Pin 1 wanted a, b; pin 2 wanted b, c. Pin 1 is removed: only pin 2's songs remain referenced.
        val orphans = DownloadPolicy.orphans(downloaded = listOf("a", "b", "c"), referenced = listOf("b", "c"))
        assertEquals(setOf("a"), orphans)
    }

    @Test fun `no pins left means every download is an orphan, and nothing referenced means nothing is kept`() {
        assertEquals(setOf("a", "b"), DownloadPolicy.orphans(listOf("a", "b"), emptyList()))
        assertTrue(DownloadPolicy.orphans(emptyList(), listOf("a")).isEmpty())
    }

    @Test fun `only missing songs are fetched, once each, in order`() {
        assertEquals(listOf("c", "a"), DownloadPolicy.missing(listOf("c", "b", "a", "c"), downloaded = setOf("b")))
    }

    @Test fun `status follows the pin's progress`() {
        fun p(synced: Long, total: Int, have: Int) = PinProgress("playlist", "p1", "Mix", null, synced, total, have)
        assertEquals(PinStatus.None, DownloadPolicy.status(null))
        assertEquals(PinStatus.Syncing(0, 0), DownloadPolicy.status(p(0, 0, 0)))
        assertEquals(PinStatus.Syncing(2, 5), DownloadPolicy.status(p(1, 5, 2)))
        assertEquals(PinStatus.Done, DownloadPolicy.status(p(1, 5, 5)))
        assertEquals(PinStatus.Done, DownloadPolicy.status(p(1, 0, 0))) // empty playlist, synced
        assertEquals(PinStatus.None, DownloadPolicy.statusOf(listOf(p(1, 1, 1)), "album", "p1"))
    }

    @Test fun `file names are safe and keep a sane extension`() {
        assertEquals("ab_c-1.flac", DownloadPolicy.fileName("ab/c-1", "FLAC"))
        assertEquals("x.audio", DownloadPolicy.fileName("x", "../../etc"))
        assertEquals("x.audio", DownloadPolicy.fileName("x", null))
    }

    @Test fun `byte sizes read like the Android storage screen`() {
        assertEquals("0 B", DownloadPolicy.bytes(0))
        assertEquals("412 MB", DownloadPolicy.bytes(412_900_000))
        assertEquals("6.2 GB", DownloadPolicy.bytes(6_200_000_000))
        assertEquals(0f, DownloadPolicy.usedFraction(0, 100), 0f)
        assertEquals(0.25f, DownloadPolicy.usedFraction(25, 75), 0.001f)
    }
}

class PlaybackSourceTest {
    private val stream = "https://music.example/rest/stream?id=s1"

    @Test fun `a downloaded file that exists is played locally`() {
        val c = PlaybackSource.choose(stream, "/data/music/s1.flac", exists = { true })
        assertTrue(c.local)
        assertEquals("file:/data/music/s1.flac", c.uri)
    }

    @Test fun `not downloaded means stream`() {
        val c = PlaybackSource.choose(stream, null, exists = { true })
        assertFalse(c.local); assertEquals(stream, c.uri)
    }

    @Test fun `a row whose file is gone falls back to the stream`() {
        val c = PlaybackSource.choose(stream, "/data/music/s1.flac", exists = { false })
        assertFalse(c.local); assertEquals(stream, c.uri)
    }
}

class RawStreamUrlTest {
    private val client = SubsonicClient("https://music.example", "justin", "secret")

    @Test fun `raw stream asks for the original file and plain stream does not`() {
        assertEquals("raw", client.streamUrl("s1", raw = true).toHttpUrl().queryParameter("format"))
        assertEquals(null, client.streamUrl("s1").toHttpUrl().queryParameter("format"))
    }
}
