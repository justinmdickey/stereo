package dev.dickey.stereo.ui.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

// Design tokens from the approved mockups (see docs/design.md): a dark and a light value for each, picked by ThemeState.
// Dark is OLED black and the default. This file and AccentColor.kt are the only places a colour literal may live.

/** One theme's neutral and status values as ARGB ints, so JVM tests can pin them. */
data class Palette(
    val background: Int, val surface: Int, val raised: Int, val hairline: Int, val track: Int,
    val text: Int, val textSecondary: Int, val textMuted: Int,
    val error: Int, val success: Int, val warning: Int, val info: Int,
    val scrimAlpha: Float,
) {
    companion object {
        val DARK = Palette(
            background = 0xFF000000.toInt(), surface = 0xFF0E0E0E.toInt(), raised = 0xFF141414.toInt(),
            hairline = 0xFF1A1A1A.toInt(), track = 0xFF262626.toInt(),
            text = 0xFFF2F2F2.toInt(), textSecondary = 0xFFA6A6A6.toInt(), textMuted = 0xFF8C8C8C.toInt(),
            error = 0xFFCF6679.toInt(), success = 0xFF22C55E.toInt(), warning = 0xFFF59E0B.toInt(), info = 0xFF3B82F6.toInt(),
            scrimAlpha = 0.6f,
        )
        val LIGHT = Palette(
            background = 0xFFF1F1EE.toInt(), surface = 0xFFF9F9F7.toInt(), raised = 0xFFFFFFFF.toInt(),
            hairline = 0xFFE4E4E0.toInt(), track = 0xFFD6D6D1.toInt(),
            text = 0xFF161616.toInt(), textSecondary = 0xFF575757.toInt(), textMuted = 0xFF696969.toInt(),
            error = 0xFFB3261E.toInt(), success = 0xFF157A3C.toInt(), warning = 0xFFA3530A.toInt(), info = 0xFF1F5FCC.toInt(),
            scrimAlpha = 0.4f,
        )
        fun of(dark: Boolean) = if (dark) DARK else LIGHT
    }
}

private val palette: Palette get() = Palette.of(ThemeState.isDark)

val Background: Color get() = Color(palette.background)
val Surface: Color get() = Color(palette.surface)
val Raised: Color get() = Color(palette.raised)
val Hairline: Color get() = Color(palette.hairline)
val Track: Color get() = Color(palette.track)
val TextPrimary: Color get() = Color(palette.text)
val TextSecondary: Color get() = Color(palette.textSecondary)
val TextMuted: Color get() = Color(palette.textMuted)
val Error: Color get() = Color(palette.error)
val Success: Color get() = Color(palette.success)
val Warning: Color get() = Color(palette.warning)
val Info: Color get() = Color(palette.info)

// The accent is live (Settings > Appearance, palette in AccentColor.kt): these read the chosen swatch, Gold by default.
/** The accent as a FILL (buttons, chips, switches, swatches, bars of data). Identical in both themes. */
val Accent: Color get() = Color(AccentState.argb)
/** The accent as text, an icon, a bar, a ring or a focus ring on the ground: dark = the swatch, light = its darker value (Gold stays bright). */
val AccentText: Color get() = Color(AccentColor.textFor(AccentState.argb, ThemeState.isDark))
/** Text and icons on an [Accent] fill: black or white, whichever contrasts (black on every swatch). Same in both themes. */
val OnAccent: Color get() = Color(AccentColor.onAccent(AccentState.argb))

/** Text and glyphs drawn ON artwork or a dark generated cover (mix covers, over-picture labels): the dark theme's text value in both themes. */
val OnArt = Color(0xFFF2F2F2)

/** The base colour of every dim layer (drawn with alpha). Black in both themes: it darkens what is under it. */
val ScrimBase = Color(0xFF000000)
/** Dim layer under a sheet or drawer, and under controls drawn on a picture (60% in dark, 40% in light; pictures keep [PictureScrimAlpha]). */
val Scrim: Color get() = ScrimBase.copy(alpha = palette.scrimAlpha)
/** The sheet scrim strength of the active theme. */
val ScrimAlpha: Float get() = palette.scrimAlpha
const val PictureScrimAlpha = 0.6f

/** The current ground as an int: what derived accent tones mix over. */
private val groundArgb: Int get() = palette.background

// Derived helpers used only by the color scheme.
val AccentDim: Color get() = Color(AccentColor.shade(AccentState.argb, AccentColor.DIM, groundArgb))

// Radii: covers 8dp, mini player 10dp, pills 17dp.
val CoverRadius = 8.dp
val MiniPlayerRadius = 10.dp
val PillRadius = 17.dp

// Data-only tones (Stats and Wrapped): the middle steps of the listening clock and the bars that are not the peak.
// They only ever fill marks (bars, clock cells); they never carry text. Clock steps: Raised, AccentDim, DataMid, DataHigh, Accent.
val DataMid: Color get() = Color(AccentColor.shade(AccentState.argb, AccentColor.MID, groundArgb))
val DataHigh: Color get() = Color(AccentColor.shade(AccentState.argb, AccentColor.HIGH, groundArgb))

// Lyric lines are one colour (TextPrimary) at three strengths, so only opacity ever animates (docs/design.md, Lyrics).
const val LyricNextAlpha = 0.60f   // not yet sung, and every line before the first one starts
const val LyricPastAlpha = 0.35f   // already sung
