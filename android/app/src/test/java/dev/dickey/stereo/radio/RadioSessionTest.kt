package dev.dickey.stereo.radio

import dev.dickey.stereo.data.QueueEntry
import org.junit.Assert.assertEquals
import org.junit.Test

class RadioSessionTest {
    private fun entry(id: String) = QueueEntry(
        id = id, title = id, artist = "", album = null, coverArt = null, durationSec = null,
        streamUrl = "", artworkUrl = null,
    )

    @Test fun `keeps only non-dj ids up to the current index, most recent first`() {
        val queue = listOf(entry("a"), entry("dj:1"), entry("b"), entry("c"), entry("dj:2"), entry("d"))
        assertEquals(listOf("c", "b", "a"), recentlyPlayed(queue, currentIndex = 3))
        assertEquals(listOf("d", "c", "b", "a"), recentlyPlayed(queue, currentIndex = queue.lastIndex))
        assertEquals(listOf("a"), recentlyPlayed(queue, currentIndex = 0))
        assertEquals(emptyList<String>(), recentlyPlayed(queue, currentIndex = -1))
    }

    @Test fun `caps at the limit, keeping the most recent`() {
        val queue = (1..25).map { entry("s$it") }
        assertEquals((25 downTo 6).map { "s$it" }, recentlyPlayed(queue, currentIndex = queue.lastIndex))
        assertEquals(listOf("s25", "s24"), recentlyPlayed(queue, currentIndex = queue.lastIndex, limit = 2))
    }
}
