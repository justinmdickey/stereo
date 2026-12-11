package dev.dickey.stereo.playback

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ScrobbleTrackerTest {
    @Test fun `nothing fires before half way`() {
        val t = ScrobbleTracker()
        assertNull(t.onProgress("a", 10_000, 100_000))
        assertNull(t.onProgress("a", 49_999, 100_000))
    }

    @Test fun `fires once at half way`() {
        val t = ScrobbleTracker()
        assertEquals("a", t.onProgress("a", 50_000, 100_000))
        assertNull(t.onProgress("a", 60_000, 100_000))
        assertNull(t.onEnded("a")) // already counted
    }

    @Test fun `a new track starts a new count`() {
        val t = ScrobbleTracker()
        assertEquals("a", t.onProgress("a", 60_000, 100_000))
        assertNull(t.onProgress("b", 1_000, 100_000))
        assertEquals("b", t.onProgress("b", 51_000, 100_000))
    }

    @Test fun `a track that ends before the poll saw half way still counts once`() {
        val t = ScrobbleTracker()
        assertNull(t.onProgress("a", 1_000, 20_000))
        assertEquals("a", t.onEnded("a"))
        assertNull(t.onEnded("a"))
    }

    @Test fun `unknown duration never fires on progress but fires on end`() {
        val t = ScrobbleTracker()
        assertNull(t.onProgress("a", 500_000, 0))
        assertEquals("a", t.onEnded("a"))
    }

    @Test fun `reset allows the same track to count again when it repeats`() {
        val t = ScrobbleTracker()
        assertEquals("a", t.onProgress("a", 60_000, 100_000))
        t.reset()
        assertEquals("a", t.onProgress("a", 60_000, 100_000))
    }

    @Test fun `no track means no scrobble`() {
        val t = ScrobbleTracker()
        assertNull(t.onProgress(null, 60_000, 100_000))
        assertNull(t.onEnded(null))
    }
}
