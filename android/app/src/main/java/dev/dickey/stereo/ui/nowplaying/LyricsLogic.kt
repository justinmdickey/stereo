package dev.dickey.stereo.ui.nowplaying

import kotlin.math.roundToInt

/** How long a manual scroll pauses auto-follow (docs/design.md, Lyrics view). */
const val LYRICS_FOLLOW_PAUSE_MS = 8_000L

/** The top of the current line sits at this share of the list height. */
const val LYRICS_ANCHOR = 0.30f

/** Scroll padding above the first line / below the last, so every line can reach the anchor. */
fun lyricsTopPad(viewportPx: Int): Int = (LYRICS_ANCHOR * viewportPx).roundToInt()
fun lyricsBottomPad(viewportPx: Int): Int = ((1f - LYRICS_ANCHOR) * viewportPx).roundToInt()

/** Scroll offset that puts a line whose content-space top is [lineTop] at the anchor, clamped to [0, [max]]. */
fun lyricsScrollTarget(lineTop: Int, viewportPx: Int, max: Int): Int =
    (lineTop - lyricsTopPad(viewportPx)).coerceIn(0, max.coerceAtLeast(0))

/**
 * The follow/pause state: a manual scroll pauses following for [pauseMs]; a tap on the pill or on a line clears it.
 * [lastManualAt] is wall-clock ms of the last manual movement, or [NEVER].
 */
data class FollowPause(val lastManualAt: Long = NEVER, val pauseMs: Long = LYRICS_FOLLOW_PAUSE_MS) {
    fun touched(now: Long) = copy(lastManualAt = now)
    fun cleared() = copy(lastManualAt = NEVER)
    /** Milliseconds of pause left at [now]; 0 when following. */
    fun remainingMs(now: Long): Long = if (lastManualAt == NEVER) 0L else (lastManualAt + pauseMs - now).coerceAtLeast(0L)
    fun paused(now: Long): Boolean = remainingMs(now) > 0L

    companion object { const val NEVER = Long.MIN_VALUE }
}

/** Whether the "Current line" pill points up: the current line's top is above the anchor position on screen. */
fun pillPointsUp(lineTop: Int, scrollValue: Int, viewportPx: Int): Boolean = lineTop - scrollValue < lyricsTopPad(viewportPx)
