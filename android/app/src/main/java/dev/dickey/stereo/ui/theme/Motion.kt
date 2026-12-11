package dev.dickey.stereo.ui.theme

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Easing

/**
 * One motion vocabulary for the whole app. Pages push in from the right edge over the old page (which shifts left
 * by [PARALLAX] and dims by [DIM]); pop is the exact reverse, and predictive back drives that same pop. Tabs slide by
 * direction. Overlays slide up from the bottom. Nothing navigates by scaling or fading a whole page.
 */
object Motion {
    /** Taps and toggles: colour, scale, a dot appearing. */
    const val QUICK = 120
    /** Content swaps inside a page: tabs, sort order, loading → loaded. */
    const val STANDARD = 180
    /** Pages and tabs sliding in, overlays sliding up. */
    const val PAGE = 300
    /** Pages and overlays leaving (pop, dismiss). */
    const val EXIT = 250

    /** Decelerate: quick start, gentle landing (Material "emphasized decelerate"). */
    val Enter: Easing = CubicBezierEasing(0.05f, 0.7f, 0.1f, 1f)
    /** Accelerate: leaves without lingering. */
    val Exit: Easing = CubicBezierEasing(0.3f, 0f, 0.8f, 0.15f)
    /** Both ends, for things that move within the page. */
    val Standard: Easing = CubicBezierEasing(0.2f, 0f, 0f, 1f)

    /** How far the page underneath shifts left (fraction of width) while a page covers it. */
    const val PARALLAX = 0.28f
    /** Black scrim alpha on the page underneath at the end of a push. */
    const val DIM = 0.30f
}
