package dev.dickey.stereo.radio

import android.content.SharedPreferences

/** Alert settings: "Notify when requests are ready" (default on) and `lastAlertAt`, the server clock of the last good poll per account. */
class RequestsPrefs(private val prefs: SharedPreferences) {
    var alertsEnabled: Boolean
        get() = prefs.getBoolean(ENABLED, true)
        set(v) { prefs.edit().putBoolean(ENABLED, v).apply() }

    /** Null until the first poll of this account has recorded the clock. */
    fun lastAlertAt(account: String): Long? = if (prefs.contains(key(account))) prefs.getLong(key(account), 0) else null

    fun setLastAlertAt(account: String, at: Long) { prefs.edit().putLong(key(account), at).apply() }

    private fun key(account: String) = "last_alert_${account.hashCode()}"

    private companion object { const val ENABLED = "alerts_enabled" }
}
