package dev.dickey.stereo.playback

/**
 * Decides when a track counts as played: once when it passes [threshold] of its length, or when it ends without having got
 * there (short or unknown duration). Returns the id to scrobble, or null. One scrobble per play; [reset] starts a new play
 * (a new item, or the same one repeating).
 */
class ScrobbleTracker(private val threshold: Double = 0.5) {
    private var currentId: String? = null
    private var fired = false

    fun onProgress(id: String?, positionMs: Long, durationMs: Long): String? {
        if (id != currentId) { currentId = id; fired = false }
        if (id == null || fired || durationMs <= 0 || positionMs < durationMs * threshold) return null
        fired = true
        return id
    }

    fun onEnded(id: String?): String? {
        if (id != currentId) { currentId = id; fired = false }
        if (id == null || fired) return null
        fired = true
        return id
    }

    fun reset() { currentId = null; fired = false }
}
