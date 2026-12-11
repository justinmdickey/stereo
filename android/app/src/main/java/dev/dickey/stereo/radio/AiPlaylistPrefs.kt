package dev.dickey.stereo.radio

import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import dev.dickey.stereo.data.SecretCipher
import kotlinx.coroutines.flow.first

/**
 * "AI playlist endpoint" setting: Default (the Stereo radio server) or Custom (base URL, model, API key). The key is
 * stored only in encrypted form ([SecretCipher], Android Keystore) and is never logged. Switching back to Default keeps
 * the custom fields but they are not sent.
 */
class AiPlaylistPrefs(private val store: DataStore<Preferences>, private val cipher: SecretCipher) {
    private val customKey = booleanPreferencesKey("custom")
    private val urlKey = stringPreferencesKey("base_url")
    private val modelKey = stringPreferencesKey("model")
    private val sealedKeyKey = stringPreferencesKey("api_key_sealed")

    data class Settings(val custom: Boolean, val endpoint: AiEndpoint)

    suspend fun settings(): Settings {
        val p = store.data.first()
        val key = p[sealedKeyKey]?.let { cipher.decrypt(it) }.orEmpty()
        return Settings(p[customKey] == true, AiEndpoint(p[urlKey].orEmpty(), p[modelKey].orEmpty(), key))
    }

    suspend fun save(custom: Boolean, endpoint: AiEndpoint) {
        store.edit {
            it[customKey] = custom
            it[urlKey] = endpoint.baseUrl.trim()
            it[modelKey] = endpoint.model.trim()
            if (endpoint.apiKey.isEmpty()) it.remove(sealedKeyKey) else it[sealedKeyKey] = cipher.encrypt(endpoint.apiKey)
        }
    }

    /** What the draft request should carry: the custom endpoint when chosen and filled in, otherwise null (server default). */
    suspend fun activeEndpoint(): AiEndpoint? = settings().takeIf { it.custom && it.endpoint.isComplete }?.endpoint
}
