package dev.dickey.stereo.stats

import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** The remembered Stats range (applies to the page and its detail lists). Default is Month (last 30 days). */
class StatsPrefs(private val prefs: SharedPreferences) {
    private val _range = MutableStateFlow(RangeChoice.parse(prefs.getString(KEY, null)))
    val range: StateFlow<RangeChoice> get() = _range

    fun setRange(r: RangeChoice) {
        _range.value = r
        prefs.edit().putString(KEY, r.key).apply()
    }

    private companion object { const val KEY = "range" }
}
