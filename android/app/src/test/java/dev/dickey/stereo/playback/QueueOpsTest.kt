package dev.dickey.stereo.playback

import dev.dickey.stereo.data.QueueEntry
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

class QueueOpsTest {
    private fun e(id: String) = QueueEntry(id, id, "A", null, null, null, "u/$id", null)
    private fun ids(l: List<QueueEntry>) = l.map { it.id }

    @Test fun `play next goes right after the current item`() {
        assertEquals(3, QueueOps.insertIndex(currentIndex = 2, size = 6, next = true))
        assertEquals(1, QueueOps.insertIndex(currentIndex = 0, size = 1, next = true))
    }

    @Test fun `add to queue goes to the end`() {
        assertEquals(6, QueueOps.insertIndex(currentIndex = 2, size = 6, next = false))
    }

    @Test fun `a stale current index is clamped into the queue`() {
        assertEquals(4, QueueOps.insertIndex(currentIndex = 9, size = 4, next = true))
        assertEquals(0, QueueOps.insertIndex(currentIndex = -1, size = 4, next = true))
    }

    @Test fun `insert keeps order and the saved queue matches the player`() {
        val q = listOf(e("a"), e("b"), e("c"))
        val next = QueueOps.insert(q, listOf(e("x"), e("y")), QueueOps.insertIndex(0, q.size, true))
        assertEquals(listOf("a", "x", "y", "b", "c"), ids(next))
        val end = QueueOps.insert(q, listOf(e("x")), QueueOps.insertIndex(0, q.size, false))
        assertEquals(listOf("a", "b", "c", "x"), ids(end))
        assertEquals(emptyList<String>(), ids(QueueOps.insert(emptyList(), emptyList(), 0)))
    }

    @Test fun `shuffle append puts new items after everything still to play`() {
        // 5 items; new windows 3,4 were dropped by ExoPlayer at random: one before the current item (2), one mid-order.
        val order = listOf(3, 1, 2, 4, 0) // current = 2
        val fixed = QueueOps.reorderShuffle(order, newFrom = 3, newCount = 2, currentIndex = 2, next = false)
        assertArrayEquals(intArrayOf(1, 2, 0, 3, 4), fixed)
    }

    @Test fun `shuffle play next puts new items straight after the current one`() {
        val order = listOf(3, 0, 1, 4, 2) // windows 3,4 new; current = 1
        val fixed = QueueOps.reorderShuffle(order, newFrom = 3, newCount = 2, currentIndex = 1, next = true)
        assertArrayEquals(intArrayOf(0, 1, 3, 4, 2), fixed)
    }

    @Test fun `shuffle reorder is a permutation of every window`() {
        val fixed = QueueOps.reorderShuffle(listOf(2, 5, 0, 4, 1, 3), 4, 2, 0, next = true)
        assertEquals((0..5).toList(), fixed.sorted())
    }

    @Test fun `confirmation messages`() {
        assertEquals("Added 12 songs to queue", QueueOps.message(EnqueueResult.QUEUED, 12, next = false))
        assertEquals("Added to queue", QueueOps.message(EnqueueResult.QUEUED, 1, next = false))
        assertEquals("Playing next", QueueOps.message(EnqueueResult.QUEUED, 1, next = true))
        assertEquals("3 songs play next", QueueOps.message(EnqueueResult.QUEUED, 3, next = true))
        assertEquals("Can't queue onto the radio", QueueOps.message(EnqueueResult.RADIO, 3, next = false))
        assertEquals("Playing 4 songs", QueueOps.message(EnqueueResult.STARTED, 4, next = false))
    }
}

class UpNextOpsTest {
    @Test fun `place a removed song back at its offset in shuffle order`() {
        // play order of windows: 3 1 [0] 2 4 ; window 5 is back, wants offset 1 after current (0)
        assertEquals(listOf(3, 1, 0, 2, 5, 4), QueueOps.placeInOrder(listOf(3, 1, 0, 2, 4, 5), 5, 0, 1).toList())
        assertEquals(listOf(3, 1, 0, 5, 2, 4), QueueOps.placeInOrder(listOf(3, 1, 0, 2, 4, 5), 5, 0, 0).toList())
        assertEquals(listOf(3, 1, 0, 2, 4, 5), QueueOps.placeInOrder(listOf(3, 1, 0, 2, 4, 5), 5, 0, 99).toList())
    }

    @Test fun `drag moves one entry in the play order`() {
        assertEquals(listOf(0, 2, 3, 1), QueueOps.moveInOrder(listOf(0, 1, 2, 3), 1, 3).toList())
        assertEquals(listOf(0, 3, 1, 2), QueueOps.moveInOrder(listOf(0, 1, 2, 3), 3, 1).toList())
        assertEquals(listOf(0, 1), QueueOps.moveInOrder(listOf(0, 1), 0, 5).toList())
    }

    @Test fun `summary and snackbar wording match the desktop`() {
        assertEquals("1 song · 4 min", QueueOps.summary(1, 240))
        assertEquals("12 songs · 1 h 5 min", QueueOps.summary(12, 3900))
        assertEquals("3 songs · 1 min", QueueOps.summary(3, 20))
        assertEquals("3 songs", QueueOps.summary(3, 0))
        assertEquals("Cleared 1 song", QueueOps.clearedMessage(1))
        assertEquals("Cleared 4 songs", QueueOps.clearedMessage(4))
        assertEquals("Removed Hello", QueueOps.removedMessage("Hello"))
    }

    @Test fun `a reorder or removal changes the sync signature, an idle app does not`() {
        val a = listOf("1", "2", "3")
        val base = syncSignature(a, "1", 1000)
        assertEquals(base, syncSignature(a, "1", 1400))
        assert(base != syncSignature(listOf("1", "3", "2"), "1", 1000))
        assert(base != syncSignature(listOf("1", "2"), "1", 1000))
    }

    @Test fun `sleep timer words`() {
        assertEquals("Sleep timer set: 30 minutes", SleepTimerText.set(SleepChoice.MIN_30))
        assertEquals("Sleep timer set: end of song", SleepTimerText.set(SleepChoice.END_OF_SONG))
        assertEquals("1 min left", SleepTimerText.status(SleepTimerState(endAtMs = 30_000), 0))
        assertEquals("12 min left", SleepTimerText.status(SleepTimerState(endAtMs = 12 * 60_000L - 10_000), 0))
        assertEquals("end of song", SleepTimerText.status(SleepTimerState(endOfSong = true), 0))
    }
}
