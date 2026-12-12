package dev.dickey.stereo.ui.theme

import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.Typography
import androidx.compose.ui.unit.sp
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

// Dark only, per docs/design.md.
private fun stereoColorScheme() = darkColorScheme(
    primary = Accent,
    onPrimary = OnAccent,
    primaryContainer = AccentDim,
    onPrimaryContainer = TextPrimary,
    secondary = TextSecondary,
    onSecondary = Background,
    background = Background,
    onBackground = TextPrimary,
    surface = Surface,
    onSurface = TextPrimary,
    surfaceVariant = Raised,
    onSurfaceVariant = TextSecondary,
    surfaceContainer = Raised,
    surfaceContainerHigh = Track,
    error = Error,
    onError = TextPrimary,
    outline = Hairline,
    outlineVariant = Hairline,
    inverseSurface = TextPrimary,
    inverseOnSurface = Background,
    scrim = Background,
)

/**
 * Material's default scale with the small body text raised from 12 to 14 sp (durations, captions, secondary lines), as
 * the desktop did in 0.8.0. Tab labels (labelMedium, 12 sp) and the 11 sp small-caps labels stay.
 */
private val StereoTypography = Typography().let {
    it.copy(bodySmall = it.bodySmall.copy(fontSize = 14.sp, lineHeight = 20.sp))
}

@Composable
fun StereoTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = stereoColorScheme(),
        typography = StereoTypography,
    ) {
        // There is no root Surface, so LocalContentColor would stay at its Color.Black default and every Text
        // without an explicit colour (artist names, mini-player title) rendered black on black. v0.1.1 bug.
        CompositionLocalProvider(LocalContentColor provides TextPrimary, content = content)
    }
}