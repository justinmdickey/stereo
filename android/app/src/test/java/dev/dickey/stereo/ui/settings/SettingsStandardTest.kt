package dev.dickey.stereo.ui.settings

import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.FakeCipher
import dev.dickey.stereo.data.SessionStore
import dev.dickey.stereo.download.DownloadPrefs
import dev.dickey.stereo.radio.AiEndpoint
import dev.dickey.stereo.radio.AiPlaylistPrefs
import dev.dickey.stereo.radio.RadioPrefs
import dev.dickey.stereo.update.ReleaseInfo
import dev.dickey.stereo.update.UpdateState
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

/** The settings rebuild is presentation only: stored values keep their keys, Connect never saves a failed check, sections keep their order. */
class SettingsStandardTest {
    @get:Rule val tmp = TemporaryFolder()
    private val server = MockWebServer()
    @After fun stop() { runCatching { server.shutdown() } }
    private fun store(name: String) = PreferenceDataStoreFactory.create { File(tmp.root, "$name.preferences_pb") }

    // ---- prefs survive ----

    @Test fun `values saved by the old settings screens are still read under the same keys`() = runTest {
        val cipher = FakeCipher()
        val radio = store("radio"); radio.edit { it[stringPreferencesKey("station_url")] = "http://radio.example:8410" }
        assertEquals("http://radio.example:8410", RadioPrefs(radio).stationUrl())
        assertTrue(RadioPrefs(radio).configured.first())

        val ai = store("ai")
        ai.edit {
            it[booleanPreferencesKey("custom")] = true
            it[stringPreferencesKey("base_url")] = "https://ai.example.com/v1"
            it[stringPreferencesKey("model")] = "some-model"
            it[stringPreferencesKey("api_key_sealed")] = cipher.encrypt("sk-test")
        }
        val st = AiPlaylistPrefs(ai, cipher).settings()
        assertTrue(st.custom); assertEquals(AiEndpoint("https://ai.example.com/v1", "some-model", "sk-test"), st.endpoint)

        val dl = store("dl"); dl.edit { it[booleanPreferencesKey("mobile_data")] = true }
        assertTrue(DownloadPrefs(dl).mobileData.first())

        val session = store("session")
        session.edit {
            it[stringPreferencesKey("server_url")] = "https://music.example.com"
            it[stringPreferencesKey("username")] = "alex"
            it[stringPreferencesKey("password_enc")] = cipher.encrypt("pw")
        }
        val creds = SessionStore(session, cipher).credentials.first()!!
        assertEquals("alex", creds.username); assertEquals("pw", creds.password)
    }

    @Test fun `changing the address after a failed check keeps the old sign-in`() = runTest {
        server.start()
        val good = """{"subsonic-response":{"status":"ok","version":"1.16.1"}}"""
        val s = SessionStore(store("s2"), FakeCipher())
        val auth = AuthRepository(s, OkHttpClient())
        server.enqueue(MockResponse().setBody(good))
        assertTrue(auth.signIn(server.url("/").toString(), "alex", "pw").isSuccess)
        val before = s.credentials.first()!!
        server.enqueue(MockResponse().setResponseCode(500))
        assertTrue(auth.signIn("https://other.invalid", "alex", "pw").isFailure)
        assertEquals(before, s.credentials.first())
    }

    // ---- Connect tests first and saves only on success ----

    @Test fun `connect does not save when the radio check fails`() = runTest {
        server.start()
        server.enqueue(MockResponse().setResponseCode(404))
        var saved = false
        val err = connectThenSave({ ServerChecks.radio(OkHttpClient(), server.url("/").toString()) }, { saved = true }, { ServerErrors.describe(it, "Radio") })
        assertFalse(saved)
        assertEquals("That address isn't a Radio server.", err)
    }

    @Test fun `connect saves when the radio answers`() = runTest {
        server.start()
        server.enqueue(MockResponse().setBody("""{"ok": true}"""))
        var saved = false
        val err = connectThenSave({ ServerChecks.radio(OkHttpClient(), server.url("/").toString()) }, { saved = true }, { ServerErrors.describe(it, "Radio") })
        assertNull(err); assertTrue(saved)
        assertEquals("/healthz", server.takeRequest().requestUrl!!.encodedPath)
    }

    @Test fun `an address with nothing behind it says so and saves nothing`() = runTest {
        server.start(); val url = server.url("/").toString(); server.shutdown()
        var saved = false
        val err = connectThenSave({ ServerChecks.radio(OkHttpClient(), url) }, { saved = true }, { ServerErrors.describe(it, "Radio") })
        assertFalse(saved)
        assertEquals("Can't reach the server. Check the address.", err)
    }

    @Test fun `a refused ai key is reported and not saved`() = runTest {
        server.start()
        server.enqueue(MockResponse().setResponseCode(401))
        var saved = false
        val err = connectThenSave({ ServerChecks.aiModels(OkHttpClient(), server.url("/v1").toString(), "bad") }, { saved = true }, { ServerErrors.describe(it, "model", ServerErrors.Refused.Key) })
        assertFalse(saved)
        assertEquals("That key was refused.", err)
        assertEquals("Bearer bad", server.takeRequest().getHeader("Authorization"))
    }

    // ---- section order ----

    @Test fun `root sections come in the standard order`() {
        val src = File("src/main/java/dev/dickey/stereo/ui/settings/SettingsScreen.kt").readText()
        val body = src.substringAfter("private fun SettingsRoot").substringBefore("// ---- sections ----")
        val calls = Regex("""^\s+(\w+Section)\(""", RegexOption.MULTILINE).findAll(body).map { it.groupValues[1] }.toList()
        assertEquals(listOf("ServersSection", "PlaybackSection", "DownloadsSection", "NotificationsSection", "StatsSection", "AppearanceSection", "AboutSection", "AppUpdateSection"), calls)
        val labels = Regex("""SettingsSection\("([^"]+)"\)""").findAll(src).map { it.groupValues[1] }.toList()
        assertEquals(listOf("Servers", "Playback", "Downloads", "Notifications", "Stats", "Appearance", "About"), labels)
        // One About row set, and the version only under Update.
        assertFalse(src.substringAfter("private fun AboutSection").substringBefore("private fun AppUpdateSection").contains("Version"))
    }

    @Test fun `licences list the app first`() {
        assertEquals("Stereo", Licences.ALL.first().name)
    }

    // ---- update row strings ----

    private val info = ReleaseInfo("v0.32.0", "0.32.0", "stereo-0.32.0.apk", "https://github.com/x/y/a.apk", 1L, "https://github.com/x/y/a.apk.sha256", "")

    @Test fun `the update section follows the standard table`() {
        fun texts(s: UpdateState) = Triple(UpdateLogic.line(s), UpdateLogic.button(s), UpdateLogic.checkLine(s))
        assertEquals(Triple(null, null, null), texts(UpdateState.Idle))
        assertEquals(Triple(null, null, "Checking…"), texts(UpdateState.Checking))
        assertEquals(Triple(null, null, "Up to date"), texts(UpdateState.UpToDate(0)))
        assertEquals(Triple(null, null, "Can't reach the update server"), texts(UpdateState.Failed("Can't reach the update server")))
        assertEquals("0.32.0 available" to "Update", UpdateLogic.line(UpdateState.Available(info)) to UpdateLogic.button(UpdateState.Available(info)))
        assertEquals("Downloading 0.32.0 · 37%" to null, UpdateLogic.line(UpdateState.Downloading(info, 37, 100)) to UpdateLogic.button(UpdateState.Downloading(info, 37, 100)))
        assertEquals("Downloading 0.32.0", UpdateLogic.line(UpdateState.Downloading(info, 37, 0)))
        assertEquals("Allow installs to continue" to "Allow", UpdateLogic.line(UpdateState.NeedsInstallPermission(info)) to UpdateLogic.button(UpdateState.NeedsInstallPermission(info)))
        assertEquals("Installing 0.32.0…" to null, UpdateLogic.line(UpdateState.Installing(info)) to UpdateLogic.button(UpdateState.Installing(info)))
        assertEquals("Ready to install 0.32.0" to "Install", UpdateLogic.line(UpdateState.AwaitingConfirmation(info)) to UpdateLogic.button(UpdateState.AwaitingConfirmation(info)))
        assertEquals("Install canceled" to "Try again", UpdateLogic.line(UpdateState.Failed("Install canceled", info)) to UpdateLogic.button(UpdateState.Failed("Install canceled", info)))
    }

    @Test fun `release notes are cut to what fits`() {
        assertEquals("Intro\n• One\n• Two", UpdateLogic.shortNotes("# Stereo 1.0\n\nIntro\n\n- One\n* Two\n\n---\nInstall steps"))
        assertEquals("• 1\n• 2…", UpdateLogic.shortNotes("- 1\n- 2\n- 3", lines = 2))
        assertEquals(401, UpdateLogic.shortNotes("a".repeat(900)).length)
        assertEquals("", UpdateLogic.shortNotes(""))
    }
}
