package dev.dickey.stereo.data

import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

/** Reversible stand-in for the Keystore; "sealed:" marks ciphertext, anything else fails like a lost key. */
class FakeCipher : SecretCipher {
    override fun encrypt(plain: String) = "sealed:$plain"
    override fun decrypt(sealed: String): String? = sealed.removePrefix("sealed:").takeIf { sealed.startsWith("sealed:") }
}

class SessionStoreTest {
    @get:Rule val tmp = TemporaryFolder()
    private val url = stringPreferencesKey("server_url")
    private val user = stringPreferencesKey("username")
    private val plain = stringPreferencesKey("password")
    private val sealedKey = stringPreferencesKey("password_enc")

    private fun ds(name: String) = PreferenceDataStoreFactory.create { File(tmp.root, "$name.preferences_pb") }

    @Test fun `decide covers every stored shape`() {
        val d = FakeCipher()::decrypt
        assertEquals(StoredSession.None, StoredSession.decide(null, null, null, null, d))
        assertEquals(StoredSession.None, StoredSession.decide("u", "n", null, null, d))
        assertEquals(StoredSession.Legacy(Credentials("u", "n", "pw")), StoredSession.decide("u", "n", "pw", null, d))
        assertEquals(StoredSession.Ready(Credentials("u", "n", "pw")), StoredSession.decide("u", "n", null, "sealed:pw", d))
        assertEquals(StoredSession.Unreadable, StoredSession.decide("u", "n", null, "garbage", d))
        // encrypted wins over a stray plaintext copy
        assertEquals(StoredSession.Ready(Credentials("u", "n", "new")), StoredSession.decide("u", "n", "old", "sealed:new", d))
    }

    @Test fun `plaintext credentials stay signed in, are encrypted and the plaintext is deleted`() = runTest {
        val data = ds("a")
        data.edit { it[url] = "http://h"; it[user] = "j"; it[plain] = "secret" }
        val store = SessionStore(data, FakeCipher())
        assertEquals(Credentials("http://h", "j", "secret"), store.credentials.first())
        store.migrate()
        val p = data.data.first()
        assertNull(p[plain])
        assertEquals("sealed:secret", p[sealedKey])
        assertEquals(Credentials("http://h", "j", "secret"), store.credentials.first())
    }

    @Test fun `unreadable ciphertext signs out cleanly and is cleared`() = runTest {
        val data = ds("b")
        data.edit { it[url] = "http://h"; it[user] = "j"; it[sealedKey] = "not-ours" }
        val store = SessionStore(data, FakeCipher())
        assertNull(store.credentials.first())
        store.migrate()
        assertTrue(data.data.first().asMap().isEmpty())
    }

    @Test fun `save never writes the password in plaintext`() = runTest {
        val data = ds("c")
        val store = SessionStore(data, FakeCipher())
        store.save(Credentials("http://h", "j", "pw"))
        val p = data.data.first()
        assertNull(p[plain]); assertEquals("sealed:pw", p[sealedKey])
        assertEquals("pw", store.credentials.first()!!.password)
    }
}
