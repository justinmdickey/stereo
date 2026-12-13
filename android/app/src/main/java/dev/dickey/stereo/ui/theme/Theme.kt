package dev.dickey.stereo.ui.theme

import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.SideEffect
import androidx.compose.material3.Typography
import androidx.compose.ui.unit.sp
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

// Dark (default) or light, per docs/design.md; every value is a live token.
private fun stereoColorScheme(): ColorScheme = (if (ThemeState.isDark) darkColorScheme() else lightColorScheme()).copy(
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
    onError = if (ThemeState.isDark) TextPrimary else Raised,
    outline = Hairline,
    outlineVariant = Hairline,
    inverseSurface = TextPrimary,
    inverseOnSurface = Background,
    scrim = ScrimBase,
).let { if (ThemeState.isDark) it else it.lightNeutrals() }

/** Material's light defaults are lavender-tinted; pin the remaining neutral roles to the tokens so nothing off-palette shows. */
private fun ColorScheme.lightNeutrals() = copy(
    surfaceContainerLowest = Background, surfaceContainerLow = Surface, surfaceContainerHighest = Track,
    surfaceDim = Background, surfaceBright = Raised, surfaceTint = Accent,
    secondaryContainer = Track, onSecondaryContainer = TextPrimary,
    tertiary = TextSecondary, onTertiary = Background, tertiaryContainer = Track, onTertiaryContainer = TextPrimary,
    errorContainer = Raised, onErrorContainer = Error,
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
    val systemDark = isSystemInDarkTheme()
    SideEffect { ThemeState.followSystem(systemDark) }
    MaterialTheme(
        colorScheme = stereoColorScheme(),
        typography = StereoTypography,
    ) {
        // There is no root Surface, so LocalContentColor would stay at its Color.Black default and every Text
        // without an explicit colour (artist names, mini-player title) rendered black on black. v0.1.1 bug.
        CompositionLocalProvider(LocalContentColor provides TextPrimary, content = content)
    }
}