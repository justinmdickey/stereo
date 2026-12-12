package dev.dickey.stereo.ui.theme

import android.content.SharedPreferences
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue

/**
 * The one accent colour: Gold by default, or one of eight curated swatches picked in Settings > Appearance.
 * This file is the only place a swatch colour is written down (a test fails on a gold literal anywhere else).
 * Pure ints, so JVM tests pin the contrast pick and the derived tones. The same eight swatches ship in the Widgets app
 * and in the Linux app (linux/src/accent.rs).
 */
object AccentColor {
    const val DEFAULT: Int = 0xFFE9B949.toInt()
    const val DEFAULT_NAME = "Gold"

    /** Curated for OLED black: each has at least 4.5:1 against #000. */
    val SWATCHES: List<Pair<String, Int>> = listOf(
        DEFAULT_NAME to DEFAULT,
        "Orange" to 0xFFF08A4B.toInt(),
        "Red" to 0xFFE5646E.toInt(),
        "Pink" to 0xFFE883B5.toInt(),
        "Purple" to 0xFFA98BFF.toInt(),
        "Blue" to 0xFF5B9BF5.toInt(),
        "Teal" to 0xFF3CC4B5.toInt(),
        "Green" to 0xFF6CC56F.toInt(),
    )

    const val BLACK: Int = 0xFF000000.toInt()
    const val WHITE: Int = 0xFFFFFFFF.toInt()

    private fun lin(c: Int): Double { val s = c / 255.0; return if (s <= 0.03928) s / 12.92 else Math.pow((s + 0.055) / 1.055, 2.4) }

    /** WCAG relative luminance of an ARGB colour (alpha ignored). */
    fun luminance(argb: Int): Double =
        0.2126 * lin((argb shr 16) and 0xFF) + 0.7152 * lin((argb shr 8) and 0xFF) + 0.0722 * lin(argb and 0xFF)

    fun contrast(a: Int, b: Int): Double {
        val la = luminance(a); val lb = luminance(b)
        return (maxOf(la, lb) + 0.05) / (minOf(la, lb) + 0.05)
    }

    /** Black or white, whichever reads better on [accent]: gold gets black, a dark blue would get white. */
    fun onAccent(accent: Int): Int = if (contrast(accent, BLACK) >= contrast(accent, WHITE)) BLACK else WHITE

    /** The accent over black at [f] (0..1): the dim tone and the two data tones are the accent at 25, 47 and 72 percent. */
    fun shade(accent: Int, f: Float): Int {
        fun ch(shift: Int) = Math.round(((accent shr shift) and 0xFF) * f)
        return (0xFF shl 24) or (ch(16) shl 16) or (ch(8) shl 8) or ch(0)
    }

    const val DIM = 0.25f
    const val MID = 0.47f
    const val HIGH = 0.72f

    /** The swatch with this name, or Gold for a missing or unknown name (an older or newer build wrote it). */
    fun byName(name: String?): Int = SWATCHES.firstOrNull { it.first == name }?.second ?: DEFAULT

    fun nameOf(argb: Int): String = SWATCHES.firstOrNull { it.second == argb }?.first ?: DEFAULT_NAME
}

/** The live accent. Reading [argb] inside a composable or a draw block re-runs it when the accent changes. */
object AccentState {
    var argb: Int by mutableIntStateOf(AccentColor.DEFAULT)
        private set

    fun set(value: Int) { argb = value }
}

/** The saved choice (the swatch's name, so a future palette change cannot misread it). */
object AccentPrefs {
    const val KEY = "accent"

    fun load(prefs: SharedPreferences): Int = AccentColor.byName(prefs.getString(KEY, null))

    /** Saves [argb] and makes it the live accent. */
    fun save(prefs: SharedPreferences, argb: Int) {
        prefs.edit().putString(KEY, AccentColor.nameOf(argb)).apply()
        AccentState.set(argb)
    }

    /** Called once at startup so the very first frame already has the saved colour. */
    fun restore(prefs: SharedPreferences) = AccentState.set(load(prefs))
}
