package dev.dickey.stereo.radio

import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map

/** What the radio remembers across launches: the backend URL and the last station per account. */
class RadioPrefs(private val store: DataStore<Preferences>) {
    private val urlKey = stringPreferencesKey("station_url")
    private fun idKey(account: String) = stringPreferencesKey("station_${account.hashCode()}")

    suspend fun stationUrl(): String = store.data.first()[urlKey]?.takeIf { it.isNotBlank() } ?: DEFAULT_URL

    /** True once a station URL is saved. Without one the radio, requests, Discover and AI playlist entries stay hidden. */
    val configured: Flow<Boolean> = store.data.map { !it[urlKey].isNullOrBlank() }

    /** null or blank clears it (no radio server). */
    suspend fun setStationUrl(url: String?) {
        store.edit { if (url.isNullOrBlank()) it.remove(urlKey) else it[urlKey] = url.trim() }
    }

    suspend fun stationId(account: String): String? = store.data.first()[idKey(account)]

    suspend fun setStationId(account: String, id: String?) {
        store.edit { if (id.isNullOrBlank()) it.remove(idKey(account)) else it[idKey(account)] = id }
    }

    companion object {
        /** No default: the radio server is self-hosted and optional (see radio/README.md). */
        const val DEFAULT_URL = ""
    }
}