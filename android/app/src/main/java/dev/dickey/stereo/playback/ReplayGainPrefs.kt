package dev.dickey.stereo.playback

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** The three steady-loudness settings, stored on this device. [version] is bumped on a change so the player re-applies the gain. */
class ReplayGainPrefs(context: Context) {
    private val prefs = context.getSharedPreferences("replaygain", Context.MODE_PRIVATE)
    private val _version = MutableStateFlow(0)

    init {
        // One-time migration: steady loudness is off by default now, including for installs that saved Track or Album.
        // The version flag keeps a later choice to turn it back on.
        migrate(prefs)
    }
    val version: StateFlow<Int> = _version

    var settings: ReplayGainSettings
        get() = ReplayGainSettings(
            mode = Mode.entries.firstOrNull { it.name == prefs.getString(KEY_MODE, null) } ?: Mode.Off,
            preampDb = prefs.getFloat(KEY_PREAMP, 0f).toDouble(),
            preventClipping = prefs.getBoolean(KEY_CLIP, true),
        ).clamped()
        set(v) {
            val c = v.clamped()
            prefs.edit().putString(KEY_MODE, c.mode.name).putFloat(KEY_PREAMP, c.preampDb.toFloat()).putBoolean(KEY_CLIP, c.preventClipping).apply()
            _version.value++
        }

    companion object {
        const val KEY_VERSION = "rg_version"
        const val CURRENT_VERSION = 1

        /** The mode to keep: forced to Off below version 1, otherwise what was saved. */
        fun migratedMode(version: Int, saved: String?): String? = if (version < CURRENT_VERSION) Mode.Off.name else saved

        /** Forces the saved mode to Off once (version below 1) and records that it was done. */
        fun migrate(prefs: android.content.SharedPreferences) {
            if (prefs.getInt(KEY_VERSION, 0) < CURRENT_VERSION) {
                prefs.edit().putString(KEY_MODE, migratedMode(prefs.getInt(KEY_VERSION, 0), null)).putInt(KEY_VERSION, CURRENT_VERSION).apply()
            }
        }

        internal const val KEY_MODE = "mode"
        private const val KEY_PREAMP = "preamp_db"
        private const val KEY_CLIP = "prevent_clipping"
    }
}
