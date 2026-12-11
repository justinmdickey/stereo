package dev.dickey.stereo

import androidx.compose.runtime.staticCompositionLocalOf

val LocalContainer = staticCompositionLocalOf<AppContainer> { error("AppContainer not provided") }
