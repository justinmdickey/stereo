package dev.dickey.stereo.stats

import dev.dickey.stereo.ui.stats.beforeHistoryLine
import dev.dickey.stereo.ui.stats.earlyLine
import dev.dickey.stereo.ui.stats.importState
import kotlinx.coroutines.test.runTest
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.concurrent.TimeUnit

@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class StatsRepositoryTest {
    private fun bundleJson(etag: String, plays: Int = 80) = """
        {"etag":"$etag","generated_at":1796679000,"ranges":{
          "30d":{"range":"30d","from":"2026-11-08","to":"2026-12-07","generated_at":1796679000,
            "totals":{"ms":123456,"plays":$plays,"songs":60,"artists":19,"albums":30,"active_days":3},
            "empty":false,"history_starts":"2026-12-05","deltas":null,
            "activity":{"granularity":"day","series":[{"key":"2026-12-05","minutes":120,"plays":30}]},
            "top_artists":[{"id":1,"name":"Ella Langley","plays":12,"ms":1000,"rank":1,"previous_rank":null,"nd_artist_id":"ar1","in_library":true}],
            "top_songs":[],"top_albums":[],"top_genres":[{"name":"Country","plays":10.5,"ms":5,"share":0.4,"rank":1}],
            "decades":{"decades":[],"top_year":null},"early":true,"unknown_future_field":1,
            "top50":{"songs":[],"artists":[],"albums":[],"genres":[]}}}}"""

    private fun setup(server: MockWebServer, file: File, now: () -> Long = { 1_000L }): StatsRepository {
        val api = StatsApi(OkHttpClient(), serverUrl = { server.url("/").toString() }, auth = { mapOf("u" to "justin", "t" to "tok", "s" to "salt") })
        return StatsRepository(api, file, account = { "acct" }, nowMs = now)
    }

    @Test fun `first open fetches and caches the bundle, a 304 keeps it and bumps the checked time`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val file = File(Files.createTempDirectory("sb").toFile(), "stats-bundle.json")
            var now = 1_000L
            val repo = setup(server, file) { now }
            assertNull(repo.cache())
            server.enqueue(MockResponse().setBody(bundleJson("e1")))
            assertEquals(RefreshResult.Updated, repo.refreshBundle())
            val first = server.takeRequest()
            assertEquals("/stereo-stats/v1/stats/bundle", first.requestUrl!!.encodedPath)
            assertNull("no etag yet", first.requestUrl!!.queryParameter("have"))
            assertEquals("justin", first.requestUrl!!.queryParameter("u"))
            assertEquals("tok", first.requestUrl!!.queryParameter("t"))
            var c = repo.cache()!!
            assertEquals("e1", c.bundle!!.etag)
            assertEquals(80, c.bundle!!.ranges["30d"]!!.totals.plays)
            assertEquals(1_000, c.fetchedAt)

            now = 5_000
            server.enqueue(MockResponse().setResponseCode(304))
            assertEquals(RefreshResult.Unchanged, repo.refreshBundle())
            assertEquals("e1", server.takeRequest().requestUrl!!.queryParameter("have"))
            c = repo.cache()!!
            assertEquals("kept", 80, c.bundle!!.ranges["30d"]!!.totals.plays)
            assertEquals("fetched stays", 1_000, c.fetchedAt)
            assertEquals("checked bumped", 5_000, c.checkedAt)

            now = 9_000
            server.enqueue(MockResponse().setBody(bundleJson("e2", plays = 95)))
            assertEquals(RefreshResult.Updated, repo.refreshBundle())
            assertEquals("e1", server.takeRequest().requestUrl!!.queryParameter("have"))
            c = repo.cache()!!
            assertEquals("e2", c.bundle!!.etag)
            assertEquals(95, c.bundle!!.ranges["30d"]!!.totals.plays)
        } finally { server.shutdown() }
    }

    @Test fun `unreachable keeps the cache readable, a cache of another account is ignored`() = runTest {
        val server = MockWebServer().also { it.start() }
        val file = File(Files.createTempDirectory("sb").toFile(), "stats-bundle.json")
        val repo = setup(server, file)
        server.enqueue(MockResponse().setBody(bundleJson("e1")))
        repo.refreshBundle()
        server.shutdown()
        try { repo.refreshBundle(); error("should fail") } catch (_: IOException) {}
        assertNotNull(repo.cache())
        val other = StatsRepository(StatsApi(OkHttpClient(), { "http://x" }, { emptyMap() }), file, account = { "someone else" })
        assertNull(other.cache())
    }

    @Test fun `a server error leaves the cache alone`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val repo = setup(server, File(Files.createTempDirectory("sb").toFile(), "stats-bundle.json"))
            server.enqueue(MockResponse().setBody(bundleJson("e1")))
            repo.refreshBundle()
            server.enqueue(MockResponse().setResponseCode(503))
            try { repo.refreshBundle(); error("should fail") } catch (e: StatsHttpException) { assertEquals(503, e.code) }
            assertEquals("e1", repo.cache()!!.bundle!!.etag)
        } finally { server.shutdown() }
    }

    @Test fun `daily refresh runs at most once a day`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            var now = 0L
            val repo = setup(server, File(Files.createTempDirectory("sb").toFile(), "stats-bundle.json")) { now }
            server.enqueue(MockResponse().setBody(bundleJson("e1")))
            repo.refreshDaily() // no cache: fetch
            assertEquals(1, server.requestCount)
            now = 3_600_000
            repo.refreshDaily() // checked an hour ago: skip
            assertEquals(1, server.requestCount)
            now = StatsRepository.DAY_MS + 1
            server.enqueue(MockResponse().setResponseCode(304))
            repo.refreshDaily()
            assertEquals(2, server.requestCount)
        } finally { server.shutdown() }
    }

    @Test fun `coverage and decks are cached in the same file and answer offline`() = runTest {
        val server = MockWebServer().also { it.start() }
        val file = File(Files.createTempDirectory("sb").toFile(), "stats-bundle.json")
        val repo = setup(server, file)
        server.enqueue(MockResponse().setBody("""{"first_play_day":"2026-12-05","last_play_day":"2026-12-07","plays_per_source":{"navidrome":80},"spotify":"none","pending_rematch":0}"""))
        assertEquals("2026-12-05", repo.coverage()!!.firstPlayDay)
        server.enqueue(MockResponse().setBody("""{"period":"2026","kind":"year","from":"2026-01-01","to":"2026-12-31","ready":true,"cards":[{"type":"opening","year":2026},{"type":"minutes","minutes":100,"plays":9}]}"""))
        assertEquals(2, repo.deck("2026")!!.cards.size)
        server.shutdown()
        assertEquals("2026-12-05", repo.coverage()!!.firstPlayDay) // from the cache
        assertEquals("opening", repo.deck("2026")!!.cards[0].type)
        assertNull(repo.deck("2025"))
        assertTrue(file.readText().contains("decks"))
    }

    // ---- without the Spotify history ----

    private fun own(server: MockWebServer, dir: File, offered: (String, Boolean) -> Unit = { _, _ -> }) = StatsRepository(
        StatsApi(OkHttpClient(), { server.url("/").toString() }, { mapOf("u" to "alex") }, ownOnly = true),
        File(dir, StatsRepository.OWN_FILE_NAME), account = { "acct" }, nowMs = { 1_000L }, switchOffered = offered,
    )

    private fun ownAnswer(body: String) = MockResponse().setHeader("X-Stereo-Spotify", "off").setBody(body)

    @Test fun `every read without spotify asks for it, the plain ones never do`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val dir = Files.createTempDirectory("sb").toFile()
            for ((repo, expect) in listOf(own(server, dir) to "0", setup(server, File(dir, StatsRepository.FILE_NAME)) to null)) {
                val calls: List<suspend () -> Any?> = listOf(
                    { repo.refreshBundle() }, { repo.coverage() }, { repo.wrappedList() }, { repo.deck("2026") }, { repo.summary("30d") },
                    { repo.top("artists", "30d", "plays", 50, 0) }, { repo.item("song", "1") },
                )
                for (call in calls) {
                    server.enqueue(ownAnswer("{}"))
                    runCatching { call() }
                    val u = server.takeRequest().requestUrl!!
                    assertEquals(u.encodedPath, expect, u.queryParameter("spotify"))
                }
            }
        } finally { server.shutdown() }
    }

    @Test fun `the two settings keep their own numbers`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val dir = Files.createTempDirectory("sb").toFile()
            val all = setup(server, File(dir, StatsRepository.FILE_NAME))
            val own = own(server, dir)
            server.enqueue(MockResponse().setBody(bundleJson("e1", plays = 900)))
            all.refreshBundle()
            server.takeRequest()
            assertNull(own.cache())
            server.enqueue(ownAnswer(bundleJson("e2", plays = 80)))
            own.refreshBundle()
            assertNull("not the other etag", server.takeRequest().requestUrl!!.queryParameter("have"))
            assertEquals(900, all.cache()!!.bundle!!.ranges["30d"]!!.totals.plays)
            assertEquals(80, own.cache()!!.bundle!!.ranges["30d"]!!.totals.plays)
        } finally { server.shutdown() }
    }

    @Test fun `a server that ignores the setting is noticed and its numbers are not kept`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val said = mutableListOf<Boolean>()
            val own = own(server, Files.createTempDirectory("sb").toFile()) { who, on -> assertEquals("acct", who); said += on }
            server.enqueue(MockResponse().setBody(bundleJson("e1", plays = 900)))
            assertTrue(runCatching { own.refreshBundle() }.exceptionOrNull() is SpotifySwitchMissing)
            assertNull(own.cache())
            assertEquals(listOf(false), said)
        } finally { server.shutdown() }
    }

    @Test fun `the setting is offered when the history is imported and the server can leave it out`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val said = mutableListOf<Boolean>()
            val api = StatsApi(OkHttpClient(), { server.url("/").toString() }, { emptyMap() })
            val repo = StatsRepository(api, File(Files.createTempDirectory("sb").toFile(), "f"), account = { "acct" }, switchOffered = { _, on -> said += on })
            for (body in listOf("""{"spotify":"imported","spotify_switch":true}""", """{"spotify":"imported"}""", """{"spotify":"none","spotify_switch":true}""")) {
                server.enqueue(MockResponse().setBody(body))
                repo.coverage()
            }
            server.enqueue(MockResponse().setResponseCode(503))
            repo.coverage()
            assertEquals("no answer says nothing", listOf(true, false, false), said)
        } finally { server.shutdown() }
        assertTrue(SpotifySetting(include = false, switchFor = "acct").ownOnly("acct"))
        assertEquals(false, SpotifySetting(include = false, switchFor = "acct").ownOnly("other"))
        assertEquals(false, SpotifySetting(include = false).ownOnly("acct"))
        assertEquals(false, SpotifySetting(switchFor = "acct").ownOnly("acct"))
    }

    @Test fun `the lines about the spotify history are true with and without it`() {
        val none = Coverage(spotify = "none")
        val imported = Coverage(spotify = "imported")
        assertEquals("Spotify history: off", importState(imported, ownOnly = true))
        assertEquals("Spotify history: imported", importState(imported, ownOnly = false))
        assertEquals("Spotify history: waiting for the export", importState(none, ownOnly = false))
        assertEquals("Stereo started counting on December 5.", beforeHistoryLine(imported, true, "December 5"))
        assertEquals("Your history starts on August 15, 2013.", beforeHistoryLine(imported, false, "August 15, 2013"))
        assertEquals("Stereo started counting on December 5. Older listening comes from the Spotify history.", beforeHistoryLine(none, false, "December 5"))
        assertEquals("Stereo started counting then.", earlyLine(imported, true))
        assertNull(earlyLine(imported, false))
    }

    // ---- a refresh that fails ----

    @Test fun `a failed daily refresh is tried again soon`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val repo = setup(server, File(Files.createTempDirectory("sb").toFile(), "stats-bundle.json"))
            server.enqueue(MockResponse().setResponseCode(500))
            server.enqueue(MockResponse().setResponseCode(503))
            server.enqueue(MockResponse().setBody(bundleJson("e1")))
            repo.refreshDaily()
            assertEquals("e1", repo.cache()!!.bundle!!.etag)
            assertEquals(80_000, testScheduler.currentTime)
        } finally { server.shutdown() }
    }

    @Test fun `retrying gives up after four tries, and at once when it cannot help`() = runTest {
        var tries = 0
        StatsRepository.retrying { tries++; throw IOException() }
        assertEquals(4, tries)
        assertEquals(380_000, testScheduler.currentTime)
        tries = 0
        StatsRepository.retrying { tries++; throw StatsHttpException(401) }
        StatsRepository.retrying { tries++; throw SpotifySwitchMissing() }
        assertEquals(2, tries)
    }

    @Test fun `only the bundle may take longer than the usual timeout`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val limits = mutableListOf<Int>()
            val http = OkHttpClient.Builder().readTimeout(30, TimeUnit.SECONDS).addInterceptor { limits += it.readTimeoutMillis(); it.proceed(it.request()) }.build()
            val api = StatsApi(http, { server.url("/").toString() }, { emptyMap() })
            server.enqueue(MockResponse().setBody(bundleJson("e1")))
            api.bundle(null)
            server.enqueue(MockResponse().setBody("{}"))
            api.coverage()
            assertEquals(listOf(120_000, 30_000), limits)
        } finally { server.shutdown() }
    }

    @Test fun `top parses genres in their own shape and ranked items with null previous rank`() {
        val g = StatsApi.parseTop("""{"range":"30d","kind":"genres","total":1,"items":[{"name":"Country","plays":10.5,"ms":9,"share":0.4,"rank":1}]}""", "genres")
        assertEquals(10.5, g.genres.single().plays, 0.0)
        val a = StatsApi.parseTop("""{"range":"30d","kind":"artists","sort":"plays","has_previous":true,"total":2,"items":[{"id":3,"name":"A","plays":5,"ms":1,"rank":1,"previous_rank":null,"in_library":false}]}""", "artists")
        assertEquals(true, a.hasPrevious)
        assertNull(a.items.single().previousRank)
    }

    @Test fun `posting plays sends a json array with the auth params and parses the reply`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val api = StatsApi(OkHttpClient(), { server.url("/").toString() }, { mapOf("u" to "justin", "t" to "tok", "s" to "salt") })
            server.enqueue(MockResponse().setBody("""{"accepted":["a"],"duplicate":["b"],"dropped":[],"rejected":[{"id":"c","reason":"bad"}]}"""))
            val reply = api.postPlays(listOf(StatsEvent("a", "t1", "2026-12-07T21:46:12Z", -300, 31_000)))
            val req = server.takeRequest()
            assertEquals("POST", req.method)
            assertEquals("/stereo-stats/v1/plays", req.requestUrl!!.encodedPath)
            assertEquals("justin", req.requestUrl!!.queryParameter("u"))
            assertTrue(req.body.readUtf8().startsWith("[{"))
            assertEquals(setOf("a", "b", "c"), reply.doneIds())
        } finally { server.shutdown() }
    }
}
