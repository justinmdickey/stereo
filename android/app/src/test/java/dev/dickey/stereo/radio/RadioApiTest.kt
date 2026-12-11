package dev.dickey.stereo.radio

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RadioApiTest {
    private val json = Json { ignoreUnknownKeys = true }

    private val nextJson = """
        {"items": [
          {"type": "song", "id": "s1", "title": "Goodness", "artist": "Pinegrove",
           "album": "Cardinal", "coverArt": "al-1", "durationSec": 301,
           "reason": "sounds like Goodness"},
          {"type": "dj", "id": "9f2c1a", "text": "That was a good one...",
           "audio_url": "/v1/dj/9f2c1a.mp3", "durationSec": null}
        ]}
    """.trimIndent()

    @Test fun `next response parses a song item with all fields`() {
        val parsed = json.decodeFromString(NextResponse.serializer(), nextJson)
        val song = parsed.items[0]
        assertEquals("song", song.type)
        assertEquals("s1", song.id)
        assertEquals("Goodness", song.title)
        assertEquals("Pinegrove", song.artist)
        assertEquals("Cardinal", song.album)
        assertEquals("al-1", song.coverArt)
        assertEquals(301, song.durationSec)
        assertEquals("sounds like Goodness", song.reason)
        assertNull(song.text)
        assertNull(song.audio_url)
        assertFalse(song.isDj)
    }

    @Test fun `next response parses a dj item`() {
        val parsed = json.decodeFromString(NextResponse.serializer(), nextJson)
        val dj = parsed.items[1]
        assertTrue(dj.isDj)
        assertEquals("9f2c1a", dj.id)
        assertEquals("That was a good one...", dj.text)
        assertEquals("/v1/dj/9f2c1a.mp3", dj.audio_url)
        assertNull(dj.durationSec)
    }

    @Test fun `dj audio url null when tts failed`() {
        val parsed = json.decodeFromString(
            NextResponse.serializer(),
            """{"items": [{"type": "dj", "id": "9f2c1a", "text": "sorry", "audio_url": null}]}""",
        )
        val dj = parsed.items[0]
        assertTrue(dj.isDj)
        assertNull(dj.audio_url)
    }
}
