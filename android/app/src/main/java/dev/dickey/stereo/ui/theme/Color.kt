package dev.dickey.stereo.ui.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

// Design tokens from the approved mockups (see docs/design.md). Dark only.

val Background = Color(0xFF000000)   // OLED black
val Surface = Color(0xFF0E0E0E)
val Raised = Color(0xFF141414)
val Hairline = Color(0xFF1A1A1A)
val Track = Color(0xFF262626)
val TextPrimary = Color(0xFFF2F2F2)
val TextSecondary = Color(0xFFA6A6A6)
val TextMuted = Color(0xFF8C8C8C)
// The accent is live (Settings > Appearance, palette in AccentColor.kt): these read the chosen swatch, Gold by default.
val Accent: Color get() = Color(AccentState.argb)
/** Text and icons on an [Accent] fill: black or white, whichever contrasts. */
val OnAccent: Color get() = Color(AccentColor.onAccent(AccentState.argb))

// Derived helpers used only by the color scheme.
val AccentDim: Color get() = Color(AccentColor.shade(AccentState.argb, AccentColor.DIM))
val Error = Color(0xFFCF6679)

// Radii: covers 8dp, mini player 10dp, pills 17dp.
val CoverRadius = 8.dp
val MiniPlayerRadius = 10.dp
val PillRadius = 17.dp

// Data-only tones (Stats and Wrapped): the middle steps of the listening clock and the bars that are not the peak.
// They only ever fill marks (bars, clock cells); they never carry text. Clock steps: Raised, AccentDim, DataMid, DataHigh, Accent.
val DataMid: Color get() = Color(AccentColor.shade(AccentState.argb, AccentColor.MID))
val DataHigh: Color get() = Color(AccentColor.shade(AccentState.argb, AccentColor.HIGH))

// Lyric lines are one colour (TextPrimary) at three strengths, so only opacity ever animates (docs/design.md, Lyrics).
const val LyricNextAlpha = 0.60f   // not yet sung, and every line before the first one starts
const val LyricPastAlpha = 0.35f   // already sung
