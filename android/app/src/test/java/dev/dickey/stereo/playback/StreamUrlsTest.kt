package dev.dickey.stereo.playback

import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StreamUrlsTest {
    private val base = "http://nd:4533/rest/stream?u=a&t=b&s=c&v=1.16.1&c=Stereo+Android&f=json&id=so-1"

    @Test
    fun `original asks for raw, lossless transcodes to opus at the target rate`() {
        val raw = StreamUrls.resolve(StreamUrls.withHints(base, "flac", 871), StreamQuality.ORIGINAL)
        assertEquals("raw", raw.url.toHttpUrl().queryParameter("format"))
        assertNull(raw.url.toHttpUrl().queryParameter("maxBitRate"))
        assertFalse(raw.transcoded)

        val n = StreamUrls.resolve(StreamUrls.withHints(base, "flac", 871), StreamQuality.NORMAL)
        val u = n.url.toHttpUrl()
        assertEquals("opus", u.queryParameter("format"))
        assertEquals("128", u.queryParameter("maxBitRate"))
        assertEquals("so-1", u.queryParameter("id"))
        assertEquals("so-1", n.songId)
        assertTrue(n.transcoded)
        assertFalse("hints must never reach the server", n.url.contains('#'))
    }

    @Test
    fun `quality levels map to kbps`() {
        fun rate(q: StreamQuality) = StreamUrls.resolve(StreamUrls.withHints(base, "flac", 900), q).url.toHttpUrl().queryParameter("maxBitRate")
        assertEquals("192", rate(StreamQuality.HIGH))
        assertEquals("128", rate(StreamQuality.NORMAL))
        assertEquals("64", rate(StreamQuality.LOW))
    }

    @Test
    fun `small lossy files are not re-encoded`() {
        assertFalse(StreamUrls.plan("mp3", 128, StreamQuality.NORMAL).transcode)
        assertFalse(StreamUrls.plan("opus", 96, StreamQuality.NORMAL).transcode)
        assertFalse(StreamUrls.plan("mp3", null, StreamQuality.NORMAL).transcode)
        assertTrue(StreamUrls.plan("mp3", 320, StreamQuality.NORMAL).transcode)
        assertTrue(StreamUrls.plan("FLAC", null, StreamQuality.LOW).transcode)
        assertFalse(StreamUrls.plan("flac", 900, StreamQuality.ORIGINAL).transcode)
        val u = StreamUrls.resolve(StreamUrls.withHints(base, "mp3", 128), StreamQuality.NORMAL).url.toHttpUrl()
        assertEquals("raw", u.queryParameter("format"))
    }

    @Test
    fun `seek offset becomes timeOffset only for transcoded streams`() {
        val seeked = StreamUrls.withOffset(StreamUrls.withHints(base, "flac", 871), 134)
        assertEquals(134, StreamUrls.offsetSeconds(seeked))
        val t = StreamUrls.resolve(seeked, StreamQuality.NORMAL).url.toHttpUrl()
        assertEquals("134", t.queryParameter("timeOffset"))
        assertEquals("opus", t.queryParameter("format"))
        // A second seek replaces the first, and 0 clears it.
        assertEquals(10, StreamUrls.offsetSeconds(StreamUrls.withOffset(seeked, 10)))
        assertEquals(0, StreamUrls.offsetSeconds(StreamUrls.withOffset(seeked, 0)))
        // On the original there is no transcoding, so the offset is ignored (the player seeks natively).
        assertNull(StreamUrls.resolve(seeked, StreamQuality.ORIGINAL).url.toHttpUrl().queryParameter("timeOffset"))
    }

    @Test
    fun `a url that names a format (downloads) is left alone`() {
        val dl = "$base&format=raw"
        val r = StreamUrls.resolve(dl, StreamQuality.LOW)
        assertEquals(dl, r.url)
        assertFalse(r.transcoded)
    }

    @Test
    fun `only the stream endpoint is rewritten`() {
        assertTrue(StreamUrls.isStreamUrl(base))
        assertFalse(StreamUrls.isStreamUrl("http://nd:4533/rest/getCoverArt?id=1"))
        assertFalse(StreamUrls.isStreamUrl("http://radio:8410/dj/audio/1.mp3"))
    }

    @Test
    fun `format line is honest about transcoding`() {
        assertEquals("FLAC · 44.1 kHz", StreamUrls.describe("FLAC · 44.1 kHz", false, StreamQuality.NORMAL, "flac"))
        assertEquals("Opus · 128 kbps (from FLAC)", StreamUrls.describe("FLAC · 44.1 kHz", true, StreamQuality.NORMAL, "flac"))
        assertEquals("Opus · 64 kbps (from MP3)", StreamUrls.describe("MP3", true, StreamQuality.LOW, "mp3"))
        assertEquals("Opus · 192 kbps", StreamUrls.describe("", true, StreamQuality.HIGH, null))
    }

    @Test
    fun `cellular and metered networks use the mobile setting`() {
        val w = StreamQuality.ORIGINAL
        val m = StreamQuality.NORMAL
        assertEquals(w, NetworkChoice.quality(cellular = false, metered = false, wifi = w, mobile = m))
        assertEquals(m, NetworkChoice.quality(cellular = true, metered = true, wifi = w, mobile = m))
        assertEquals(m, NetworkChoice.quality(cellular = false, metered = true, wifi = w, mobile = m))
    }

    @Test
    fun `settings parse with defaults`() {
        assertEquals(StreamQuality.NORMAL, StreamQuality.parse(null, StreamQuality.NORMAL))
        assertEquals(StreamQuality.LOW, StreamQuality.parse("LOW", StreamQuality.NORMAL))
        assertEquals(StreamQuality.NORMAL, StreamQuality.parse("bogus", StreamQuality.NORMAL))
    }
}
