package dev.dickey.stereo.update

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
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
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.security.MessageDigest

private fun sha(b: ByteArray) = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }

private fun releaseJson(base: String, tag: String = "v0.2.0", apk: ByteArray, prerelease: Boolean = false, withSha: Boolean = true, apkUrl: String? = null): String {
    val v = tag.removePrefix("v")
    val shaAsset = if (withSha) """,{"name":"stereo-$v.apk.sha256","size":84,"browser_download_url":"$base/justin/stereo/releases/download/$tag/stereo-$v.apk.sha256"}""" else ""
    return """{"id":1,"tag_name":"$tag","draft":false,"prerelease":$prerelease,"body":"Notes here","assets":[
        {"name":"stereo-$v.apk","size":${apk.size},"browser_download_url":"${apkUrl ?: "$base/justin/stereo/releases/download/$tag/stereo-$v.apk"}"}$shaAsset]}"""
}

private fun one(json: String) = ReleaseParser.newest("[$json]")

class VersionsTest {
    @Test fun `newer means a bigger major, minor or patch`() {
        assertTrue(Versions.isNewer("0.2.0", "0.1.0"))
        assertTrue(Versions.isNewer("v0.1.1", "0.1.0"))
        assertTrue(Versions.isNewer("1.0.0", "0.9.9"))
        assertTrue(Versions.isNewer("0.10.0", "0.9.0")) // numeric, not text
        assertFalse(Versions.isNewer("0.1.0", "0.1.0"))
        assertFalse(Versions.isNewer("0.0.9", "0.1.0"))
    }

    @Test fun `a dev build is older than any real release`() {
        assertTrue(Versions.isNewer("0.1.0", "0.0.0-dev"))
    }

    @Test fun `rubbish never counts as newer`() {
        assertFalse(Versions.isNewer("abc", "0.1.0"))
        assertFalse(Versions.isNewer("0.2.0", "x.y"))
    }
}

class ChecksumTest {
    private val h = "a".repeat(64)
    @Test fun `reads sha256sum output and bare hashes`() {
        assertEquals(h, Checksum.parse("$h  stereo-0.2.0.apk\n", "stereo-0.2.0.apk"))
        assertEquals(h, Checksum.parse("$h *stereo-0.2.0.apk", "stereo-0.2.0.apk"))
        assertEquals(h, Checksum.parse(h.uppercase() + "\n", "stereo-0.2.0.apk"))
    }

    @Test fun `a hash for another file or a short hash is refused`() {
        assertNull(Checksum.parse("$h  other.apk", "stereo-0.2.0.apk"))
        assertNull(Checksum.parse("abc123  stereo-0.2.0.apk", "stereo-0.2.0.apk"))
        assertNull(Checksum.parse("", "x"))
    }
}

class ReleaseParserTest {
    @Test fun `picks the apk and its checksum`() {
        val r = one(releaseJson("https://git.example", apk = ByteArray(10)))!!
        assertEquals("v0.2.0", r.tag); assertEquals("0.2.0", r.version); assertEquals("stereo-0.2.0.apk", r.apkName)
        assertEquals(10, r.apkSize); assertNotNull(r.sha256Url); assertEquals("Notes here", r.notes)
    }

    @Test fun `prereleases drafts and releases without an apk are ignored`() {
        assertNull(one(releaseJson("https://x", apk = ByteArray(1), prerelease = true)))
        assertNull(one("""{"tag_name":"v1.0.0","draft":true,"prerelease":false,"assets":[{"name":"stereo-1.0.0.apk","size":1,"browser_download_url":"https://x/f"}]}"""))
        assertNull(one("""{"tag_name":"v1.0.0","draft":false,"prerelease":false,"assets":[]}"""))
        assertNull(one("""{"tag_name":"v1.0.0","draft":false,"prerelease":false,"assets":[{"name":"frigate-1.apk","size":1,"browser_download_url":"https://x/f"}]}"""))
        assertNull(one("""{"tag_name":"linux-1.0.0","draft":false,"prerelease":false,"assets":[{"name":"stereo-1.0.0.apk","size":1,"browser_download_url":"https://x/f"}]}"""))
    }

    @Test fun `the highest version wins whatever the order, and a newest release without an apk does not hide it`() {
        val a = ByteArray(1)
        val linuxOnly = """{"tag_name":"v0.11.0","draft":false,"prerelease":false,"assets":[{"name":"stereo-linux-0.11.0-1-x86_64.pkg.tar.zst","size":1,"browser_download_url":"https://x/l"}]}"""
        val list = listOf(linuxOnly, releaseJson("https://x", "v0.9.0", a), releaseJson("https://x", "v0.10.0", a), releaseJson("https://x", "v0.2.0", a))
        assertEquals("0.10.0", ReleaseParser.newest(list.joinToString(",", "[", "]"))!!.version)
        assertNull(ReleaseParser.newest("[]"))
    }

    @Test fun `an answer that is not a list is an error, not up to date`() {
        try { ReleaseParser.newest("<html>sign in</html>"); fail() } catch (e: UpdateException) { assertEquals("Can't reach the update server", e.message) }
    }

    @Test fun `a release with no checksum asset parses but has no checksum url`() {
        assertNull(one(releaseJson("https://x", apk = ByteArray(1), withSha = false))!!.sha256Url)
    }
}

class GitHubUpdateSourceTest {
    @get:Rule val tmp = TemporaryFolder()
    private val server = MockWebServer()
    @After fun stop() { server.shutdown() }

    private fun base() = server.url("/").toString().trimEnd('/')
    private fun source(): GitHubUpdateSource {
        server.start()
        return GitHubUpdateSource(OkHttpClient(), baseUrl = base(), repo = "justin/stereo", requireHttps = false)
    }

    @Test fun `latest asks the releases endpoint without credentials`() = runTest {
        val s = source()
        server.enqueue(MockResponse().setBody("[${releaseJson(base(), apk = ByteArray(2000))}]"))
        assertEquals("v0.2.0", s.latest()!!.tag)
        val req = server.takeRequest()
        assertEquals("/repos/justin/stereo/releases", req.requestUrl!!.encodedPath)
        assertEquals("30", req.requestUrl!!.queryParameter("per_page"))
        assertNull(req.getHeader("Authorization"))
    }

    @Test fun `rate limiting is a network error`() = runTest {
        val s = source()
        server.enqueue(MockResponse().setResponseCode(403))
        try { s.latest(); fail() } catch (e: UpdateException) { assertEquals("Too many checks. Try again later", e.message) }
    }

    @Test fun `errors say what happened in plain words`() = runTest {
        val s = source()
        server.enqueue(MockResponse().setResponseCode(502))
        try { s.latest(); fail() } catch (e: UpdateException) { assertEquals("The update server answered 502", e.message) }
        server.shutdown()
        try { s.latest(); fail() } catch (e: UpdateException) { assertEquals("Can't reach the update server", e.message) }
    }

    @Test fun `with https required a redirect to http is not followed`() {
        assertFalse(GitHubUpdateSource(OkHttpClient()).http.followSslRedirects)
    }

    private fun downloadSetup(apk: ByteArray, shaText: String): ReleaseInfo {
        server.enqueue(MockResponse().setBody(shaText))
        server.enqueue(MockResponse().setBody(okio.Buffer().write(apk)))
        return one(releaseJson(base(), apk = apk))!!
    }

    @Test fun `download verifies the checksum and keeps the file`() = runTest {
        val apk = ByteArray(300_000) { (it * 7).toByte() }
        val s = source()
        val info = downloadSetup(apk, "${sha(apk)}  stereo-0.2.0.apk\n")
        var last = 0L
        val f = s.download(info, tmp.newFolder("u")) { d, _ -> last = d }
        assertTrue(f.isFile); assertEquals(apk.size.toLong(), f.length()); assertEquals(apk.size.toLong(), last)
    }

    @Test fun `a download that does not match its sha256 is deleted and refused`() = runTest {
        val apk = ByteArray(5000) { it.toByte() }
        val s = source()
        val info = downloadSetup(apk, "${"0".repeat(64)}  stereo-0.2.0.apk\n")
        val dir = tmp.newFolder("u2")
        try { s.download(info, dir) { _, _ -> }; fail() } catch (e: UpdateException) { assertEquals(UpdateException.Kind.ChecksumMismatch, e.kind) }
        assertEquals(0, dir.listFiles()!!.size)
    }

    @Test fun `a release without a checksum file is never installed`() = runTest {
        val s = source()
        val info = one(releaseJson(base(), apk = ByteArray(10), withSha = false))!!
        try { s.download(info, tmp.newFolder("u3")) { _, _ -> }; fail() } catch (e: UpdateException) { assertEquals(UpdateException.Kind.NoChecksum, e.kind) }
        assertEquals(0, server.requestCount)
    }

    @Test fun `an asset that points at another host is refused`() = runTest {
        val s = source()
        val apk = ByteArray(10)
        val info = one(releaseJson(base(), apk = apk, apkUrl = "http://evil.example:1/stereo-0.2.0.apk"))!!
        server.enqueue(MockResponse().setBody("${sha(apk)}  stereo-0.2.0.apk"))
        try { s.download(info, tmp.newFolder("u4")) { _, _ -> }; fail() } catch (e: UpdateException) { assertEquals(UpdateException.Kind.UntrustedHost, e.kind) }
    }

    @Test fun `a short download is a size mismatch`() = runTest {
        val apk = ByteArray(5000) { it.toByte() }
        val s = source()
        server.enqueue(MockResponse().setBody("${sha(apk.copyOf(100))}  stereo-0.2.0.apk"))
        server.enqueue(MockResponse().setBody(okio.Buffer().write(apk.copyOf(100))))
        val info = one(releaseJson(base(), apk = apk))!!
        try { s.download(info, tmp.newFolder("u5")) { _, _ -> }; fail() } catch (e: UpdateException) { assertEquals(UpdateException.Kind.SizeMismatch, e.kind) }
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class UpdateManagerTest {
    @get:Rule val tmp = TemporaryFolder()

    private class FakeSource(var info: ReleaseInfo?, var fail: UpdateException? = null) : UpdateSource {
        var latestCalls = 0; var downloads = 0
        override suspend fun latest(): ReleaseInfo? { latestCalls++; fail?.let { throw it }; return info }
        override suspend fun download(info: ReleaseInfo, dir: File, progress: (Long, Long) -> Unit): File {
            downloads++; dir.mkdirs(); progress(5, 10)
            return File(dir, info.apkName).apply { writeText("apk") }
        }
    }

    private class FakeInstaller(var allowed: Boolean = true) : ApkInstaller {
        val installed = mutableListOf<String>(); var settingsOpened = 0; var abandoned = 0; var cleared = 0
        override fun abandonSessions() { abandoned++ }
        override fun clearConfirmNotification() { cleared++ }
        override fun canInstall() = allowed
        override fun openInstallPermissionSettings() { settingsOpened++ }
        override fun install(apk: File, expectedVersion: String) { installed += expectedVersion }
    }

    private fun info(v: String) = ReleaseInfo("v$v", v, "stereo-$v.apk", "u", 3, "s", "n")

    private fun TestScope.manager(
        src: FakeSource, prefs: MemoryUpdatePrefs = MemoryUpdatePrefs(), inst: FakeInstaller = FakeInstaller(),
        now: () -> Long = { 1_000_000_000L }, enabled: Boolean = true, current: String = "0.1.0",
    ) = UpdateManager(src, prefs, inst, current, tmp.root, this, enabled, now)

    private val hour = 3_600_000L

    @Test fun `a newer release is offered, an equal one is not`() = runTest(StandardTestDispatcher()) {
        val src = FakeSource(info("0.2.0"))
        val m = manager(src)
        m.checkNow(); runCurrent()
        assertTrue(m.state.value is UpdateState.Available)
        src.info = info("0.1.0")
        m.checkNow(); runCurrent()
        assertTrue(m.state.value is UpdateState.UpToDate)
    }

    @Test fun `the automatic check runs at most every six hours`() = runTest(StandardTestDispatcher()) {
        val src = FakeSource(info("0.1.0"))
        var now = 10 * 24 * hour
        val m = manager(src, now = { now })
        m.checkIfDue(); runCurrent()
        now += 5 * hour; m.checkIfDue(); runCurrent()
        assertEquals(1, src.latestCalls)
        now += 2 * hour; m.checkIfDue(); runCurrent()
        assertEquals(2, src.latestCalls)
    }

    @Test fun `no release at all is up to date`() = runTest(StandardTestDispatcher()) {
        val m = manager(FakeSource(null))
        m.checkNow(); runCurrent()
        assertTrue(m.state.value is UpdateState.UpToDate)
    }

    @Test fun `an update on offer is found again after a restart, and not asked for again meanwhile`() = runTest(StandardTestDispatcher()) {
        val src = FakeSource(info("0.2.0")); val prefs = MemoryUpdatePrefs()
        val m = manager(src, prefs)
        m.checkIfDue(); runCurrent(); m.checkIfDue(); runCurrent()
        assertEquals("0.2.0", m.state.value.offered?.version); assertEquals(1, src.latestCalls)
        val restarted = manager(src, prefs)
        restarted.checkIfDue(); runCurrent()
        assertEquals("0.2.0", restarted.state.value.offered?.version)
    }

    @Test fun `allowing installs continues without another tap`() = runTest(StandardTestDispatcher()) {
        val src = FakeSource(info("0.2.0")); val inst = FakeInstaller(allowed = false)
        val m = manager(src, inst = inst)
        m.checkNow(); runCurrent(); m.onTap(); runCurrent(); m.onTap(); runCurrent()
        m.onAppBackground(); m.onAppForeground(); runCurrent()
        assertTrue(inst.installed.isEmpty()) // back without allowing: still asks
        inst.allowed = true
        m.onAppBackground(); m.onAppForeground(); runCurrent()
        assertEquals(listOf("0.2.0"), inst.installed); assertEquals(1, src.downloads)
    }

    @Test fun `install downloads once, then hands the file to the installer`() = runTest(StandardTestDispatcher()) {
        val src = FakeSource(info("0.2.0")); val inst = FakeInstaller()
        val m = manager(src, inst = inst)
        m.checkNow(); runCurrent(); m.install(); runCurrent()
        assertEquals(listOf("0.2.0"), inst.installed); assertEquals(1, src.downloads)
        assertTrue(m.state.value is UpdateState.Installing)
    }

    @Test fun `without the install permission the tap opens settings, then continues without downloading again`() = runTest(StandardTestDispatcher()) {
        val src = FakeSource(info("0.2.0")); val inst = FakeInstaller(allowed = false)
        val m = manager(src, inst = inst)
        m.checkNow(); runCurrent(); m.onTap(); runCurrent()
        assertTrue(m.state.value is UpdateState.NeedsInstallPermission); assertTrue(inst.installed.isEmpty())
        m.onTap(); runCurrent()
        assertEquals(1, inst.settingsOpened)
        inst.allowed = true; m.onTap(); runCurrent()
        assertEquals(listOf("0.2.0"), inst.installed); assertEquals(1, src.downloads)
    }

    @Test fun `a failed check the user asked for says why, a background one stays quiet`() = runTest(StandardTestDispatcher()) {
        val src = FakeSource(null, UpdateException(UpdateException.Kind.Network, "no route"))
        val m = manager(src)
        m.checkIfDue(); runCurrent()
        assertFalse(m.state.value is UpdateState.Failed)
        m.checkNow(); runCurrent()
        assertEquals("no route", (m.state.value as UpdateState.Failed).message)
    }

    @Test fun `a debug build never updates`() = runTest(StandardTestDispatcher()) {
        val src = FakeSource(info("9.9.9"))
        val m = manager(src, enabled = false)
        m.checkNow(); m.checkIfDue(); runCurrent()
        assertEquals(UpdateState.Disabled, m.state.value); assertEquals(0, src.latestCalls)
    }

    // --- install confirmation: the app left while Android wanted a tap ---

    private suspend fun TestScope.installing(m: UpdateManager) { m.checkNow(); runCurrent(); m.install(); runCurrent() }

    @Test fun `in the background the confirm screen is held and the notification posted, not launched`() = runTest(StandardTestDispatcher()) {
        val m = manager(FakeSource(info("0.2.0")))
        installing(m)
        var launched = 0; var notified = 0
        m.onConfirmationNeeded({ launched++ }, { notified++ })
        assertTrue(m.state.value is UpdateState.AwaitingConfirmation)
        assertEquals(0, launched); assertEquals(1, notified)
    }

    @Test fun `with the app in front the confirm screen opens at once`() = runTest(StandardTestDispatcher()) {
        val m = manager(FakeSource(info("0.2.0")))
        installing(m); m.onAppForeground()
        var launched = 0; var notified = 0
        m.onConfirmationNeeded({ launched++ }, { notified++ })
        assertEquals(1, launched); assertEquals(0, notified)
    }

    @Test fun `the held confirm screen opens once when the app comes back`() = runTest(StandardTestDispatcher()) {
        val m = manager(FakeSource(info("0.2.0")))
        installing(m)
        var launched = 0
        m.onConfirmationNeeded({ launched++ }, {})
        m.onAppForeground()
        assertEquals(1, launched)
        m.onAppBackground(); m.onAppForeground()
        assertEquals(1, launched)
        m.launchConfirm() // "Install now" still works
        assertEquals(2, launched)
    }

    @Test fun `a failed confirm launch is a retryable failure`() = runTest(StandardTestDispatcher()) {
        val m = manager(FakeSource(info("0.2.0")))
        installing(m); m.onAppForeground()
        m.onConfirmationNeeded({ error("blocked") }, {})
        val s = m.state.value as UpdateState.Failed
        assertNotNull(s.info)
    }

    @Test fun `no status within the timeout fails the install so Retry works`() = runTest(StandardTestDispatcher()) {
        val inst = FakeInstaller()
        val m = manager(FakeSource(info("0.2.0")), inst = inst)
        installing(m)
        val base = inst.abandoned
        assertTrue(m.state.value is UpdateState.Installing)
        advanceTimeBy(119_000); runCurrent()
        assertTrue(m.state.value is UpdateState.Installing)
        advanceTimeBy(2_000); runCurrent()
        val f = m.state.value as UpdateState.Failed
        assertNotNull(f.info); assertEquals(base + 1, inst.abandoned)
        m.onTap(); runCurrent()
        assertEquals(2, inst.installed.size)
    }

    @Test fun `the timeout does not touch an install that is waiting for the user`() = runTest(StandardTestDispatcher()) {
        val m = manager(FakeSource(info("0.2.0")))
        installing(m)
        m.onConfirmationNeeded({}, {})
        advanceTimeBy(10 * 60_000L); runCurrent()
        assertTrue(m.state.value is UpdateState.AwaitingConfirmation)
    }

    @Test fun `Cancel abandons the session and offers the release again`() = runTest(StandardTestDispatcher()) {
        val inst = FakeInstaller()
        val m = manager(FakeSource(info("0.2.0")), inst = inst)
        installing(m)
        var launched = 0
        val base = inst.abandoned
        m.onConfirmationNeeded({ launched++ }, {})
        m.cancelInstall()
        assertTrue(m.state.value is UpdateState.Available); assertEquals(base + 1, inst.abandoned)
        m.onAppForeground(); assertEquals(0, launched) // nothing left to open
        m.install(); runCurrent()
        assertEquals(2, inst.installed.size) // installs again, without downloading again
    }

    @Test fun `Cancel also works while still Installing`() = runTest(StandardTestDispatcher()) {
        val m = manager(FakeSource(info("0.2.0")))
        installing(m)
        m.cancelInstall()
        assertTrue(m.state.value is UpdateState.Available)
        advanceTimeBy(10 * 60_000L); runCurrent()
        assertTrue(m.state.value is UpdateState.Available)
    }

    @Test fun `dismissing the system dialog lands in a retryable Failed state`() = runTest(StandardTestDispatcher()) {
        val inst = FakeInstaller()
        val m = manager(FakeSource(info("0.2.0")), inst = inst)
        installing(m)
        m.onConfirmationNeeded({}, {})
        m.onInstallStatus(false, "Install canceled")
        val f = m.state.value as UpdateState.Failed
        assertEquals("Install canceled", f.message); assertNotNull(f.info)
        m.onTap(); runCurrent()
        assertEquals(2, inst.installed.size)
    }

    @Test fun `a late status after Cancel is ignored`() = runTest(StandardTestDispatcher()) {
        val m = manager(FakeSource(info("0.2.0")))
        installing(m)
        m.cancelInstall()
        m.onInstallStatus(false, "Install canceled")
        assertTrue(m.state.value is UpdateState.Available)
    }

    @Test fun `stale install sessions are abandoned once, on the first check after a start`() = runTest(StandardTestDispatcher()) {
        val inst = FakeInstaller()
        val m = manager(FakeSource(info("0.2.0")), inst = inst)
        m.checkNow(); runCurrent(); m.checkNow(); runCurrent()
        assertEquals(1, inst.abandoned)
    }

    @Test fun `a held confirmation is not abandoned by the first check`() = runTest(StandardTestDispatcher()) {
        val inst = FakeInstaller()
        val m = manager(FakeSource(info("0.2.0")), inst = inst)
        m.checkNow(); runCurrent(); m.install(); runCurrent()
        val before = inst.abandoned
        m.onConfirmationNeeded({}, {})
        m.checkNow(); runCurrent()
        assertEquals(before, inst.abandoned)
        assertTrue(m.state.value is UpdateState.AwaitingConfirmation)
    }
}
