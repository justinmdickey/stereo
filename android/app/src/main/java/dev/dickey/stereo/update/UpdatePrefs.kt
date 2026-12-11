package dev.dickey.stereo.update

import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.longPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import kotlinx.coroutines.flow.first

/** What the updater remembers across launches. */
interface UpdatePrefs {
    suspend fun lastCheckMillis(): Long
    suspend fun setLastCheck(millis: Long)
    /** A release the user said "Later" to; the automatic check does not offer it again (Check for updates still shows it). */
    suspend fun skippedTag(): String?
    suspend fun setSkippedTag(tag: String?)
}

class DataStoreUpdatePrefs(private val store: DataStore<Preferences>) : UpdatePrefs {
    private object Keys {
        val last = longPreferencesKey("last_check")
        val skipped = stringPreferencesKey("skipped_tag")
    }

    override suspend fun lastCheckMillis(): Long = store.data.first()[Keys.last] ?: 0L
    override suspend fun setLastCheck(millis: Long) { store.edit { it[Keys.last] = millis } }
    override suspend fun skippedTag(): String? = store.data.first()[Keys.skipped]
    override suspend fun setSkippedTag(tag: String?) { store.edit { if (tag == null) it.remove(Keys.skipped) else it[Keys.skipped] = tag } }
}

class MemoryUpdatePrefs(var last: Long = 0, var skipped: String? = null) : UpdatePrefs {
    override suspend fun lastCheckMillis() = last
    override suspend fun setLastCheck(millis: Long) { last = millis }
    override suspend fun skippedTag() = skipped
    override suspend fun setSkippedTag(tag: String?) { skipped = tag }
}
