package dev.dickey.stereo.stats

import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet

/** The "Include Spotify history" setting. It only works where the server can leave those plays out: [switchFor] is the account it said so for. */
data class SpotifySetting(val include: Boolean = true, val switchFor: String? = null) {
    fun offered(account: String) = switchFor == account
    /** True: ask only for what Stereo counted itself. */
    fun ownOnly(account: String) = !include && offered(account)
}

/** The remembered Stats range (applies to the page and its detail lists; default is Month, the last 30 days) and the Spotify setting. */
class StatsPrefs(private val prefs: SharedPreferences) {
    private val _range = MutableStateFlow(RangeChoice.parse(prefs.getString(KEY, null)))
    val range: StateFlow<RangeChoice> get() = _range

    fun setRange(r: RangeChoice) {
        _range.value = r
        prefs.edit().putString(KEY, r.key).apply()
    }

    private val _spotify = MutableStateFlow(SpotifySetting(prefs.getBoolean(SPOTIFY, true), prefs.getString(SWITCH_FOR, null)))
    val spotify: StateFlow<SpotifySetting> get() = _spotify

    fun setSpotify(include: Boolean) {
        _spotify.update { it.copy(include = include) }
        prefs.edit().putBoolean(SPOTIFY, include).apply()
    }

    /** What the server said about [account]. The choice itself is kept, for when the server can do it again. */
    fun setSwitchOffered(account: String, offered: Boolean) {
        val now = _spotify.updateAndGet { if (offered) it.copy(switchFor = account) else if (it.offered(account)) it.copy(switchFor = null) else it }
        prefs.edit().putString(SWITCH_FOR, now.switchFor).apply()
    }

    private companion object {
        const val KEY = "range"
        const val SPOTIFY = "spotify"
        const val SWITCH_FOR = "spotify_switch_for"
    }
}
