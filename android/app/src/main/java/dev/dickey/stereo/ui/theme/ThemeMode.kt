package dev.dickey.stereo.ui.theme

import android.content.SharedPreferences
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/** Settings > Appearance > Theme. Dark is the default; an unknown saved name means Dark. */
enum class ThemeMode(val label: String) {
    System("System"), Light("Light"), Dark("Dark");

    companion object {
        fun byName(name: String?): ThemeMode = entries.firstOrNull { it.label == name } ?: Dark
    }
}

/**
 * The live theme. Every colour token in Color.kt reads [isDark], so changing [mode] repaints the whole app without a restart.
 * [systemDark] follows the phone's day/night setting and only matters while the mode is System.
 */
object ThemeState {
    var mode: ThemeMode by mutableStateOf(ThemeMode.Dark)
        private set
    var systemDark: Boolean by mutableStateOf(true)
        private set

    val isDark: Boolean get() = when (mode) {
        ThemeMode.Dark -> true
        ThemeMode.Light -> false
        ThemeMode.System -> systemDark
    }

    fun set(value: ThemeMode) { mode = value }
    fun followSystem(value: Boolean) { systemDark = value }
}

/** The saved choice, by name. */
object ThemePrefs {
    const val KEY = "theme"

    fun load(prefs: SharedPreferences): ThemeMode = ThemeMode.byName(prefs.getString(KEY, null))

    /** Saves [mode] and makes it the live theme. */
    fun save(prefs: SharedPreferences, mode: ThemeMode) {
        prefs.edit().putString(KEY, mode.label).apply()
        ThemeState.set(mode)
    }

    /** Called once at startup so the very first frame already has the saved theme. */
    fun restore(prefs: SharedPreferences) = ThemeState.set(load(prefs))
}
