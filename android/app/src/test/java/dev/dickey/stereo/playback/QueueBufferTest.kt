package dev.dickey.stereo.playback

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class QueueBufferTest {
    private val base = "http://nd.example.com/rest/stream?u=a&t=b&s=c&v=1.16.1&c=Stereo+Android&f=json&id=so-1"

    /** A linear queue of [n] windows; -1 past the end. */
    private fun linear(n: Int): (Int) -> Int = { i -> if (i + 1 < n) i + 1 else -1 }

    @Test
    fun `the next N songs after the current one, in order`() {
        assertEquals(listOf(3, 4, 5), QueueBuffer.upcoming(2, 3, linear(20)))
        assertEquals(listOf(8, 9), QueueBuffer.upcoming(7, 5, linear(10))) // queue ends before N
        assertTrue(QueueBuffer.upcoming(9, 5, linear(10)).isEmpty())
        assertTrue("Off", QueueBuffer.upcoming(0, 0, linear(10)).isEmpty())
        assertTrue(QueueBuffer.upcoming(-1, 5, linear(10)).isEmpty())
    }

    @Test
    fun `follows the player's own order for shuffle and wraps for repeat all without repeating a song`() {
        val shuffled = intArrayOf(4, 1, 3, 0, 2) // play order of a 5 song queue
        val next: (Int) -> Int = { i -> val p = shuffled.indexOf(i); if (p + 1 < shuffled.size) shuffled[p + 1] else -1 }
        assertEquals(listOf(3, 0, 2), QueueBuffer.upcoming(1, 5, next))
        val repeatAll: (Int) -> Int = { i -> (i + 1) % 3 }
        assertEquals(listOf(1, 2), QueueBuffer.upcoming(0, 10, repeatAll)) // stops when it comes back to the current song
        assertTrue(QueueBuffer.upcoming(0, 5) { 0 }.isEmpty()) // repeat one
    }

    @Test
    fun `a song is stored under what is actually played`() {
        val flacNormal = StreamUrls.resolve(StreamUrls.withHints(base, "flac", 900), StreamQuality.NORMAL)
        val flacLow = StreamUrls.resolve(StreamUrls.withHints(base, "flac", 900), StreamQuality.LOW)
        val flacOriginal = StreamUrls.resolve(StreamUrls.withHints(base, "flac", 900), StreamQuality.ORIGINAL)
        val smallMp3 = StreamUrls.resolve(StreamUrls.withHints(base, "mp3", 128), StreamQuality.NORMAL)
        assertEquals("so-1|opus|128", flacNormal.cacheKey)
        assertEquals("so-1|opus|64", flacLow.cacheKey)
        assertEquals("so-1|raw", flacOriginal.cacheKey)
        assertEquals("not re-encoded, so it is the raw file", "so-1|raw", smallMp3.cacheKey)
        assertNotEquals(flacNormal.cacheKey, flacLow.cacheKey)
    }

    @Test
    fun `the key ignores the login salt and token, so a fresh URL for the same song finds the same bytes`() {
        val a = StreamUrls.resolve(StreamUrls.withHints(base, "flac", 900), StreamQuality.NORMAL)
        val b = StreamUrls.resolve(StreamUrls.withHints(base.replace("t=b", "t=zzz").replace("s=c", "s=yyy"), "flac", 900), StreamQuality.NORMAL)
        assertEquals(a.cacheKey, b.cacheKey)
    }

    @Test
    fun `a transcoded tail after a seek is never cached`() {
        val seeked = StreamUrls.withOffset(StreamUrls.withHints(base, "flac", 900), 90)
        assertNull(StreamUrls.resolve(seeked, StreamQuality.NORMAL).cacheKey)
        // a raw file seeks with ranges, so the offset does not matter
        assertEquals("so-1|raw", StreamUrls.resolve(seeked, StreamQuality.ORIGINAL).cacheKey)
        assertNull(QueueBuffer.key(null, false, StreamQuality.ORIGINAL, 0))
    }

    @Test
    fun `a half-stored transcode is read from the network, a half-stored raw file from the cache`() {
        assertTrue(QueueBuffer.useCache("so-1|raw") { false })
        assertFalse(QueueBuffer.useCache("so-1|opus|128") { false })
        assertTrue(QueueBuffer.useCache("so-1|opus|128") { true })
        assertFalse("no key, no cache", QueueBuffer.useCache(null) { true })
    }

    @Test
    fun `mobile data and metered networks need the setting`() {
        assertTrue(QueueBuffer.networkAllowed(online = true, metered = false, mobileData = false))
        assertFalse(QueueBuffer.networkAllowed(online = true, metered = true, mobileData = false))
        assertTrue(QueueBuffer.networkAllowed(online = true, metered = true, mobileData = true))
        assertFalse(QueueBuffer.networkAllowed(online = false, metered = false, mobileData = true))
    }

    @Test
    fun `choices are Off, 3, 5 and 10`() {
        assertEquals(listOf("Off", "3 songs", "5 songs", "10 songs"), QueueBuffer.CHOICES.map { QueueBuffer.label(it) })
        assertTrue(QueueBuffer.DEFAULT_COUNT in QueueBuffer.CHOICES)
    }
}
