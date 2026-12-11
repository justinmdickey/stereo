package dev.dickey.stereo.data

import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import dev.dickey.stereo.api.SubsonicException
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException

class AuthRepositoryTest {
    @get:Rule val tmp = TemporaryFolder()
    private val server = MockWebServer()
    @After fun stop() { runCatching { server.shutdown() } }

    private fun repo(name: String): Pair<AuthRepository, SessionStore> {
        val store = SessionStore(PreferenceDataStoreFactory.create { File(tmp.root, "$name.preferences_pb") }, FakeCipher())
        return AuthRepository(store, OkHttpClient()) to store
    }

    private val ok = """{"subsonic-response":{"status":"ok","version":"1.16.1"}}"""
    private val denied = """{"subsonic-response":{"status":"failed","version":"1.16.1","error":{"code":40,"message":"Wrong username or password"}}}"""

    @Test fun `successful sign-in pings the server and stores the credentials`() = runTest {
        server.start()
        server.enqueue(MockResponse().setBody(ok))
        val (auth, store) = repo("a")
        val result = auth.signIn(server.url("/").toString(), " justin ", "pw")
        assertTrue(result.isSuccess)
        assertEquals("/rest/ping", server.takeRequest().requestUrl!!.encodedPath)
        val saved = store.credentials.first()!!
        assertEquals("justin", saved.username); assertEquals("pw", saved.password)
        assertTrue(saved.serverUrl.startsWith("http://"))
    }

    @Test fun `wrong password is not stored and reads as a password problem`() = runTest {
        server.start()
        server.enqueue(MockResponse().setBody(denied))
        val (auth, store) = repo("b")
        val result = auth.signIn(server.url("/").toString(), "justin", "nope")
        assertTrue(result.isFailure)
        assertEquals("Wrong username or password", AuthRepository.describe(result.exceptionOrNull()!!))
        assertNull(store.credentials.first())
    }

    @Test fun `an unreachable server is reported and nothing is stored`() = runTest {
        server.start()
        val url = server.url("/").toString()
        server.shutdown()
        val (auth, store) = repo("c")
        val result = auth.signIn(url, "justin", "pw")
        assertTrue(result.isFailure)
        assertTrue(AuthRepository.describe(result.exceptionOrNull()!!).startsWith("Can't reach"))
        assertNull(store.credentials.first())
    }

    @Test fun `sign out clears the credentials`() = runTest {
        server.start()
        server.enqueue(MockResponse().setBody(ok))
        val (auth, store) = repo("d")
        auth.signIn(server.url("/").toString(), "justin", "pw")
        auth.signOut()
        assertNull(store.credentials.first())
    }

    @Test fun `blank fields and garbage urls are rejected before any request`() = runTest {
        val (auth, _) = repo("e")
        assertTrue(auth.signIn("", "u", "p").isFailure)
        assertTrue(auth.signIn("https://x.example", "", "p").isFailure)
        assertTrue(auth.signIn("https://x.example", "u", "").isFailure)
    }

    @Test fun `urls are normalised`() {
        assertEquals("https://music.example.com", AuthRepository.normalizeUrl("music.example.com/"))
        assertEquals("http://192.0.2.5:4533", AuthRepository.normalizeUrl(" http://192.0.2.5:4533 "))
        assertEquals("https://host.example/navidrome", AuthRepository.normalizeUrl("https://host.example/navidrome/"))
        assertNull(AuthRepository.normalizeUrl("ftp://host"))
        assertNull(AuthRepository.normalizeUrl("   "))
    }

    @Test fun `describe maps errors to plain messages`() {
        assertEquals("Wrong username or password", AuthRepository.describe(SubsonicException(40, "x")))
        assertTrue(AuthRepository.describe(IOException("boom")).startsWith("Can't reach"))
        assertTrue(AuthRepository.describe(SubsonicException(70, "x")).contains("70"))
    }
}
