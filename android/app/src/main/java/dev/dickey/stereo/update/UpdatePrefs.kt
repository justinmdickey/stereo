package dev.dickey.stereo.update

import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.longPreferencesKey
import kotlinx.coroutines.flow.first

/** What the updater remembers across launches. */
interface UpdatePrefs {
    suspend fun lastCheckMillis(): Long
    suspend fun setLastCheck(millis: Long)
}

class DataStoreUpdatePrefs(private val store: DataStore<Preferences>) : UpdatePrefs {
    private object Keys {
        val last = longPreferencesKey("last_check")
    }

    override suspend fun lastCheckMillis(): Long = store.data.first()[Keys.last] ?: 0L
    override suspend fun setLastCheck(millis: Long) { store.edit { it[Keys.last] = millis } }
}

class MemoryUpdatePrefs(var last: Long = 0) : UpdatePrefs {
    override suspend fun lastCheckMillis() = last
    override suspend fun setLastCheck(millis: Long) { last = millis }
}
