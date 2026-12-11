package dev.dickey.stereo.playback

import dev.dickey.stereo.data.QueueEntry

/** What [PlaybackController.enqueue] did, so the UI can word its confirmation. */
enum class EnqueueResult { STARTED, QUEUED, RADIO, NOT_READY }

/** The pure parts of "Play next" / "Add to queue": where items go, and how ExoPlayer's shuffle order must treat them. */
object QueueOps {
    /** Index in the queue the new items are inserted at: right after the current item, or the end. */
    fun insertIndex(currentIndex: Int, size: Int, next: Boolean): Int =
        if (next) (currentIndex + 1).coerceIn(0, size) else size

    fun insert(queue: List<QueueEntry>, entries: List<QueueEntry>, at: Int): List<QueueEntry> {
        val i = at.coerceIn(0, queue.size)
        return queue.take(i) + entries + queue.drop(i)
    }

    /**
     * ExoPlayer drops items added later at random spots in the shuffle order, including spots already played, so
     * they might never come up. Given the order after the insert ([order]: window indices in play order), puts the
     * new windows [newFrom, newFrom + newCount) right after the current one ([next]) or at the very end.
     */
    fun reorderShuffle(order: List<Int>, newFrom: Int, newCount: Int, currentIndex: Int, next: Boolean): IntArray {
        val fresh = (newFrom until newFrom + newCount).toList()
        val rest = order.filter { it !in newFrom until newFrom + newCount }
        val pos = rest.indexOf(currentIndex)
        val at = if (next && pos >= 0) pos + 1 else rest.size
        return (rest.take(at) + fresh + rest.drop(at)).toIntArray()
    }

    /** "Added 12 songs to queue", "Playing next", ... */
    fun message(result: EnqueueResult, count: Int, next: Boolean): String = when (result) {
        EnqueueResult.RADIO -> "Can't queue onto the radio"
        EnqueueResult.NOT_READY -> "Player isn't ready yet"
        EnqueueResult.STARTED -> if (count == 1) "Playing" else "Playing $count songs"
        EnqueueResult.QUEUED -> when {
            next && count == 1 -> "Playing next"
            next -> "$count songs play next"
            count == 1 -> "Added to queue"
            else -> "Added $count songs to queue"
        }
    }

    /**
     * Where [window] goes in the play [order] (window indices in play order) so it sits [offset] songs after the current
     * one: used to put a removed song back where it was, in shuffle mode too. [offset] past the end means the very end.
     */
    fun placeInOrder(order: List<Int>, window: Int, currentIndex: Int, offset: Int): IntArray {
        val rest = order.filter { it != window }
        val pos = rest.indexOf(currentIndex)
        val remaining = if (pos >= 0) rest.size - pos - 1 else rest.size
        val at = if (pos >= 0) pos + 1 + offset.coerceIn(0, remaining) else rest.size
        return (rest.take(at) + window + rest.drop(at)).toIntArray()
    }

    /** The play order after the song at play position [from] is dragged to play position [to]. */
    fun moveInOrder(order: List<Int>, from: Int, to: Int): IntArray {
        if (from !in order.indices || to !in order.indices) return order.toIntArray()
        val list = order.toMutableList()
        list.add(to, list.removeAt(from))
        return list.toIntArray()
    }

    /** "12 songs · 1 h 5 min": the Up next header; the same wording and rounding as the desktop's. */
    fun summary(count: Int, totalSec: Long): String {
        val songs = "$count ${if (count == 1) "song" else "songs"}"
        if (totalSec <= 0) return songs
        val h = totalSec / 3600
        val m = (totalSec / 60) % 60
        return "$songs · " + if (h > 0) "$h h $m min" else "${maxOf(m, 1)} min"
    }

    /** "Removed <title>" / "Cleared 3 songs": the snackbar texts (the desktop's toasts say the same). */
    fun removedMessage(title: String) = "Removed $title"
    fun clearedMessage(count: Int) = "Cleared $count ${if (count == 1) "song" else "songs"}"
}
