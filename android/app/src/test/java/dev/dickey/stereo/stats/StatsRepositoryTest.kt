package dev.dickey.stereo.stats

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
