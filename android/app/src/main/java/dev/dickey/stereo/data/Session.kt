package dev.dickey.stereo.data

import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map

data class Credentials(val serverUrl: String, val username: String, val password: String)

sealed interface SessionState {
    /** DataStore has not answered yet; the UI shows a black screen rather than flashing the sign-in form. */
    data object Loading : SessionState
    data object SignedOut : SessionState
    data class SignedIn(val credentials: Credentials) : SessionState
}

/** What the stored session fields mean; pure so it can be tested without Android. */
sealed interface StoredSession {
    data object None : StoredSession
    /** Encrypted password that decrypts: signed in, nothing to migrate. */
    data class Ready(val credentials: Credentials) : StoredSession
    /** Older plaintext password: signed in now, and it must be re-saved encrypted and the plaintext deleted. */
    data class Legacy(val credentials: Credentials) : StoredSession
    /** An encrypted password that cannot be read (restored file, new device, lost key): sign in again. */
    data object Unreadable : StoredSession

    companion object {
        fun decide(url: String?, user: String?, plain: String?, sealed: String?, decrypt: (String) -> String?): StoredSession {
            if (url == null || user == null) return None
            if (sealed != null) {
                val pw = decrypt(sealed) ?: return Unreadable
                return Ready(Credentials(url, user, pw))
            }
            return if (plain != null) Legacy(Credentials(url, user, plain)) else None
        }
    }
}

/**
 * Server URL and username live in a DataStore file; the password only as AES-GCM ciphertext under a Keystore key
 * ([SecretCipher]). The plaintext password of builds before this one is migrated on first read and then deleted. A
 * password that cannot be decrypted reads as signed out and the leftovers are cleared.
 */
class SessionStore(private val store: DataStore<Preferences>, private val cipher: SecretCipher) {
    private object Keys {
        val url = stringPreferencesKey("server_url")
        val user = stringPreferencesKey("username")
        val password = stringPreferencesKey("password") // legacy plaintext, removed by migration
        val sealed = stringPreferencesKey("password_enc")
    }

    private fun decide(p: Preferences) = StoredSession.decide(p[Keys.url], p[Keys.user], p[Keys.password], p[Keys.sealed], cipher::decrypt)

    val credentials: Flow<Credentials?> = store.data.map { p ->
        when (val d = decide(p)) {
            is StoredSession.Ready -> d.credentials
            is StoredSession.Legacy -> d.credentials
            else -> null
        }
    }

    /** Run once at start: encrypts a legacy plaintext password (deleting it) or clears an unreadable one. */
    suspend fun migrate() {
        store.edit { p ->
            when (val d = decide(p)) {
                is StoredSession.Legacy -> {
                    p[Keys.sealed] = cipher.encrypt(d.credentials.password)
                    p.remove(Keys.password)
                }
                is StoredSession.Unreadable -> p.clear()
                else -> {}
            }
        }
    }

    suspend fun save(c: Credentials) {
        val sealed = cipher.encrypt(c.password)
        store.edit {
            it[Keys.url] = c.serverUrl
            it[Keys.user] = c.username
            it[Keys.sealed] = sealed
            it.remove(Keys.password)
        }
    }

    suspend fun clear() {
        store.edit { it.clear() }
    }
}
