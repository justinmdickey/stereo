package dev.dickey.stereo.download

import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map

/** Download settings. Default is Wi-Fi (unmetered networks) only. */
class DownloadPrefs(private val store: DataStore<Preferences>) {
    private val key = booleanPreferencesKey("mobile_data")
    val mobileData: Flow<Boolean> = store.data.map { it[key] ?: false }
    suspend fun mobileData(): Boolean = mobileData.first()
    suspend fun setMobileData(on: Boolean) { store.edit { it[key] = on } }
}
