package dev.dickey.stereo.ui.nowplaying

/** Fling speed (dp/s) that opens a sub-view from Main on its own, whatever the distance. */
const val OPEN_FLING_DP_S = 400f
/** Distance (dp) dragged up from Main that opens a sub-view on its own. */
const val OPEN_DRAG_DP = 64f
/** Fling speed (dp/s) that returns from a sub-view to Main on its own. */
const val CLOSE_FLING_DP_S = 600f
/** Distance (dp) pulled down from the top of a sub-view that returns to Main on its own. */
const val CLOSE_DRAG_DP = 96f

/** Where a finger movement goes: the sheet drag (down-to-close) and the Main/sub-view progress (0 = Main, 1 = sub-view). */
data class Pan(val sheet: Float, val sub: Float)

/** Lets the swipe logic ask a sub-view's list whether it is scrolled to its very top. */
class ScrollProbe {
    var atTop: () -> Boolean = { true }
}

/**
 * Applies one vertical drag [delta] (px, positive = down). Up moves towards the sub-view, down moves back to Main.
 * Only when the gesture began on Main ([closeAllowed]) may a down-drag past Main pull the sheet down to close;
 * a down-drag that began in a sub-view stops at Main. [travelPx] is how far the art has to slide for a full change.
 */
fun applyPan(sheet: Float, sub: Float, delta: Float, travelPx: Float, closeAllowed: Boolean): Pan {
    val travel = travelPx.coerceAtLeast(1f)
    var s = sheet
    var l = sub
    if (delta < 0f) {
        // Up: first undo any sheet pull, then open the sub-view.
        val undo = minOf(s, -delta)
        s -= undo
        l = (l + (-delta - undo) / travel).coerceIn(0f, 1f)
    } else if (delta > 0f) {
        val toCover = minOf(l * travel, delta)
        l = (l - toCover / travel).coerceIn(0f, 1f)
        if (closeAllowed) s += delta - toCover
    }
    return Pan(s, l)
}

/**
 * Whether the sub-view is open after the finger lets go. [startOpen] is the rest position the gesture began from;
 * [progress] is 0..1 now, [travelDp] the distance of a full change and [velocityDpS] the vertical release speed
 * (negative = up). From Main: more than 64 dp up, or faster than 400 dp/s up, opens. From a sub-view: more than
 * 96 dp down, or faster than 600 dp/s down, returns to Main. Anything less stays where it began.
 */
fun settleSubOpen(startOpen: Boolean, progress: Float, travelDp: Float, velocityDpS: Float): Boolean =
    if (!startOpen) progress * travelDp > OPEN_DRAG_DP || velocityDpS <= -OPEN_FLING_DP_S
    else !((1f - progress) * travelDp > CLOSE_DRAG_DP || velocityDpS >= CLOSE_FLING_DP_S)

/**
 * Whether a scroll the list could not use may pull the art back: only finger input (never fling momentum), only
 * downwards, only with the sub-view fully open, and only when this drag began with the list at its top.
 */
fun pullsArtBack(userInput: Boolean, availableY: Float, subProgress: Float, startedAtTop: Boolean): Boolean =
    userInput && startedAtTop && availableY > 0f && subProgress >= 0.999f
