package dev.dickey.stereo.radio

import dev.dickey.stereo.api.SubsonicClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RadioMappingTest {
    // No network: SubsonicClient's streamUrl/coverArtUrl only build URLs.
    private val client = SubsonicClient("https://example.com/subsonic", "user", "pass")
    private val djUrl: (String) -> String = { "https://radio.example$it" }

    @Test fun `fetches more when three or fewer upcoming tracks`() {
        assertTrue(shouldFetchMore(queueSize = 5, currentIndex = 2)) // 2 upcoming
        assertTrue(shouldFetchMore(queueSize = 4, currentIndex = 1)) // 2 upcoming
        assertTrue(shouldFetchMore(queueSize = 3, currentIndex = 0)) // 2 upcoming
        assertFalse(shouldFetchMore(queueSize = 6, currentIndex = 2)) // 3 upcoming
        assertFalse(shouldFetchMore(queueSize = 10, currentIndex = 0))
    }

    @Test fun `dj item without audio_url maps to null`() {
        val dj = RadioItem(type = "dj", id = "9f2c1a", text = "back in a moment")
        assertNull(dj.toQueueEntry(client, djUrl))
    }

    @Test fun `dj item with audio_url maps to a dj-prefixed entry`() {
        val dj = RadioItem(type = "dj", id = "9f2c1a", text = "back in a moment", audio_url = "/v1/dj/9f2c1a.mp3")
        val entry = dj.toQueueEntry(client, djUrl)
        assertEquals("dj:9f2c1a", entry?.id)
        assertEquals("DJ break", entry?.title)
        assertEquals("Stereo FM", entry?.artist)
        assertEquals("https://radio.example/v1/dj/9f2c1a.mp3", entry?.streamUrl)
    }
}