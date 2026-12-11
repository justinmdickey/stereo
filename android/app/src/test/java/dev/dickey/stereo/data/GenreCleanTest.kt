package dev.dickey.stereo.data

import dev.dickey.stereo.api.Genre
import dev.dickey.stereo.radio.RadioApi
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.math.abs

/** Invented genres only: parsing, the fallback, merging raw tags into canonical genres, incremental albums, the refresh. */
class GenreCleanTest {
    private fun obj(s: String): JsonObject = Json.parseToJsonElement(s).jsonObject

    private val clean = """{"ready":true,"version":100.0,
      "raw":{"Hip-Hop":{"to":["hip hop"],"stage":"alias"},"Rap":{"to":["hip hop"],"stage":"alias"},"hip hop":{"to":["hip hop"],"stage":"exact"},
        "Chicago Blues":{"to":["blues"],"stage":"token"},"Blues":{"to":["blues"],"stage":"exact"},"Delta Blues":{"to":["delta blues"],"stage":"exact"},
        "www.example.invalid":{"to":[],"stage":"junk"},"Zanthem":{"to":[],"stage":"unmapped"}},
      "canonical":{
        "hip hop":{"label":"Hip hop","family":"Hip hop","parents":[],"ancestors":[],"albums":5,"songs":50},
        "blues":{"label":"Blues","family":"Blues","parents":[],"ancestors":[],"albums":3,"songs":30},
        "delta blues":{"label":"Delta blues","family":"Blues","parents":["blues"],"ancestors":["blues"],"albums":1,"songs":9},
        "country blues":{"label":"Country blues","family":"Blues","parents":["blues"],"ancestors":["blues"],"albums":0,"songs":0}}}"""

    private val graph = """{"version":100.0,"nodes":[{"id":"hip hop","family":"Hip hop","albums":5},{"id":"blues","family":"Blues","albums":3},{"id":"delta blues","family":"Blues","albums":1},{"id":"country blues","family":"Blues","albums":0}],
      "edges":[["blues","delta blues",0.9,0.5,1.0,0.0],["blues","country blues",0.8,0.5,1.0,0.0],["hip hop","blues",0.12,0.1,0.0,0.3]]}"""

    private fun albumsJson(version: Double, full: Boolean, body: String, removed: String = "[]", next: Int? = null) =
        """{"ready":true,"version":$version,"full":$full,"albums":{$body},"removed":$removed${if (next != null) ""","next":$next""" else ""}}"""

    private val albums = """"al-1":{"g":["hip hop"],"f":["Hip hop"],"a":0},"al-2":{"g":["blues","hip hop"],"f":["Blues","Hip hop"],"a":0},
        "al-3":{"g":["delta blues"],"f":["Blues"],"a":1},"al-4":{"g":["blues"],"f":["Blues"],"a":0}"""

    private fun store(): GenreStore {
        var s = GenreStore(key = "k").withClean(obj(clean))!!
        s = s.withGraph(obj(graph))!!
        return s.withAlbums(obj(albumsJson(100.0, true, albums)), true)!!
    }

    private fun g(v: String, songs: Int, albums: Int) = Genre(value = v, songCount = songs, albumCount = albums)

    @Test fun `a not ready answer changes nothing`() {
        val s = GenreStore(key = "k")
        assertNull(s.withClean(obj("""{"ready":false,"status":{}}""")))
        assertNull(s.withAlbums(obj("""{"ready":false}"""), true))
        assertNull(s.withGraph(obj("""{"ready":false,"nodes":[],"edges":[]}""")))
        assertFalse(s.ready)
        assertFalse(s.graphReady)
    }

    @Test fun `raw tags merge into canonical genres`() {
        val raw = listOf(g("Hip-Hop", 30, 3), g("Rap", 15, 2), g("hip hop", 5, 1), g("Chicago Blues", 12, 1), g("Blues", 18, 2), g("Delta Blues", 9, 1), g("www.example.invalid", 9, 1), g("Zanthem", 4, 1), g("Other", 3, 1))
        val l = store().list(raw)
        // three spellings are one entry; junk and the empty-album ancestor are gone; the unplaced tag stays; "Other" is junk
        assertEquals(listOf("Hip hop", "Blues", "Delta blues", "Zanthem"), l.map { it.label })
        assertEquals(listOf("Hip-Hop", "Rap", "hip hop"), l[0].tags)
        assertEquals(5, l[0].albums)
        assertEquals(listOf("Blues", "Chicago Blues"), l[1].tags)
        assertTrue(l[3].raw && l[3].tags == listOf("Zanthem"))
        assertEquals("Hip hop", l[0].family)
    }

    @Test fun `without a ready store the raw tags stay as they are`() {
        val raw = listOf(g("rap", 5, 1), g("Hip-Hop", 30, 3), g("Other", 1, 1))
        for (st in listOf(null, GenreStore(key = "k"))) {
            assertEquals(listOf("Hip-Hop", "rap", "Other"), GenreClean.viewList(st, raw).map { it.value })
        }
        // a ready store cleans the same list: the server's genres, not the three raw spellings
        assertEquals(listOf("Hip hop", "Blues", "Delta blues"), GenreClean.viewList(store(), raw).map { it.value })
        assertFalse(GenreStore(key = "k").graphReady)
    }

    @Test fun `names resolve to canonical keys`() {
        val s = store()
        assertEquals("hip hop", s.resolve("Hip hop"))
        assertEquals("hip hop", s.resolve("rap"))
        assertEquals("blues", s.resolve("chicago blues"))
        assertNull(s.resolve("Zanthem"))
    }

    @Test fun `albums can be in several genres and a genre includes its subgenres`() {
        val s = store()
        assertEquals(listOf("al-2", "al-4"), s.albumIds("blues", false))
        assertEquals(listOf("al-2", "al-3", "al-4"), s.albumIds("blues", true))
        assertEquals(listOf("al-1", "al-2"), s.albumIds("hip hop", true))
        assertTrue("al-2" in s.albumIds("hip hop", false) && "al-2" in s.albumIds("blues", false))
        assertEquals(listOf("Blues", "Chicago Blues", "Delta Blues"), s.rawTags("blues", true))
    }

    @Test fun `incremental albums upsert and remove, a full answer replaces`() {
        var s = store()
        s = s.withAlbums(obj(albumsJson(200.0, false, """"al-1":{"g":["blues"],"f":["Blues"],"a":0},"al-9":{"g":["hip hop"],"f":[],"a":0}""", removed = """["al-4"]""")), true)!!
        assertEquals(200.0, s.albumsVersion, 0.0)
        assertEquals(listOf("al-1", "al-2"), s.albumIds("blues", false))
        assertTrue("al-9" in s.albumIds("hip hop", false))
        assertFalse("al-4" in s.albums)
        s = s.withAlbums(obj(albumsJson(300.0, true, """"al-5":{"g":["blues"],"f":[],"a":0}""")), true)!!
        assertEquals(1, s.albums.size)
    }

    @Test fun `a paged full answer keeps its earlier pages`() {
        var s = GenreStore(key = "k")
        s = s.withAlbums(obj(albumsJson(1.0, true, """"a":{"g":["x"]}""", next = 1)), true)!!
        s = s.withAlbums(obj(albumsJson(1.0, true, """"b":{"g":["x"]}""")), false)!!
        assertEquals(2, s.albums.size)
    }

    @Test fun `the map input drops genres without albums and their edges`() {
        val (genres, edges) = store().mapInput()
        assertEquals(3, genres.size)
        assertTrue(genres.none { it.label == "Country blues" })
        assertEquals(2, edges.size)
        assertTrue(edges.all { it.first < 3 && it.second < 3 })
    }

    @Test fun `the clean graph takes the server's families and edges`() {
        val (genres, edges) = store().mapInput()
        val gr = GenreMap.buildClean(genres, edges)
        assertEquals(3, gr.nodes.size)
        fun fam(n: String) = gr.fams[gr.nodes.first { it.name == n }.fam].name
        assertEquals("Hip hop", fam("Hip hop"))
        assertEquals("Blues", fam("Delta blues"))
        val b = gr.nodes.indexOfFirst { it.name == "Blues" }; val d = gr.nodes.indexOfFirst { it.name == "Delta blues" }
        val e = gr.edges.first { it.a == minOf(b, d) && it.b == maxOf(b, d) }
        assertTrue(abs(e.w - 0.9) < 1e-9 && !e.weak)
        assertTrue(gr.edges.any { it.weak })
    }

    @Test fun `a server family beats the built in table, an unknown one is Other`() {
        val gr = GenreMap.buildClean(listOf(GenreMap.CleanGenre("Roots dub", "Reggae", 10, 2), GenreMap.CleanGenre("Odd thing", "Nonsense", 5, 1)), listOf(Triple(0, 1, 0.5)))
        fun fam(l: String) = gr.fams[gr.nodes.first { it.name == l }.fam].name
        assertEquals("Reggae", fam("Roots dub"))
        assertEquals("Other", fam("Odd thing"))
    }

    @Test fun `the cache round trips for the same key only`() {
        val text = GenreClean.encode(store())
        val back = GenreClean.decode(text, "k")!!
        assertEquals(100.0, back.version, 0.0)
        assertEquals(4, back.albums.size)
        assertEquals(listOf("hip hop"), back.canonOfRaw("RAP"))
        assertNull(GenreClean.decode(text, "someone else"))
        assertNull(GenreClean.decode("not json", "k"))
    }

    private fun fetcher(routes: Map<String, String>, seen: MutableList<Pair<String, List<Pair<String, String>>>>): suspend (String, List<Pair<String, String>>) -> JsonObject =
        { p, q -> seen += p to q; obj(routes[p] ?: "{}") }

    @Test fun `the first refresh is full, the same version is unchanged`() = runBlocking {
        val seen = mutableListOf<Pair<String, List<Pair<String, String>>>>()
        val f = fetcher(mapOf("/v1/genres/clean" to clean, "/v1/genres/graph" to graph, "/v1/genres/albums" to albumsJson(100.0, true, """"al-1":{"g":["blues"],"f":[],"a":0}""")), seen)
        val r = GenreClean.refresh(f, null, "k", 1000) as GenreClean.Refresh.Updated
        assertTrue(r.store.ready && r.store.graphReady)
        assertEquals(1, r.store.albums.size)
        assertEquals(1000L, r.store.fullAt)
        assertTrue(seen.none { p -> p.second.any { it.first == "since" } })
        val before = seen.size
        assertTrue(GenreClean.refresh(f, r.store, "k", 2000) is GenreClean.Refresh.Unchanged)
        assertEquals(before + 1, seen.size)
    }

    @Test fun `a new version asks for changes since the cached one, an old full fetch is redone in full`() = runBlocking {
        val c2 = clean.replace(""""version":100.0""", """"version":200.0""")
        val seen = mutableListOf<Pair<String, List<Pair<String, String>>>>()
        val inc = fetcher(mapOf("/v1/genres/clean" to c2, "/v1/genres/albums" to albumsJson(200.0, false, """"al-9":{"g":["blues"],"f":[],"a":0}""")), seen)
        val old = store().copy(fullAt = 1000)
        val r = GenreClean.refresh(inc, old, "k", 2000) as GenreClean.Refresh.Updated
        assertEquals(200.0, r.store.version, 0.0)
        assertTrue("al-9" in r.store.albums && "al-1" in r.store.albums)
        assertEquals(1000L, r.store.fullAt)
        assertTrue(seen.any { it.first == "/v1/genres/albums" && it.second.any { q -> q.first == "since" && q.second.startsWith("100") } })
        seen.clear()
        val full = fetcher(mapOf("/v1/genres/clean" to c2, "/v1/genres/albums" to albumsJson(200.0, true, """"al-1":{"g":["blues"],"f":[],"a":0}""")), seen)
        val r2 = GenreClean.refresh(full, old, "k", 1000 + GenreClean.FULL_EVERY_SECS + 5) as GenreClean.Refresh.Updated
        assertEquals(1, r2.store.albums.size)
        assertTrue(seen.none { p -> p.second.any { it.first == "since" } })
    }

    @Test fun `not ready keeps the cache`() = runBlocking {
        val f = fetcher(mapOf("/v1/genres/clean" to """{"ready":false}"""), mutableListOf())
        assertTrue(GenreClean.refresh(f, store(), "k", 1) is GenreClean.Refresh.NotReady)
    }

    @Test fun `the repository serves the cache, refreshes at most every ten minutes and survives a dead server`() = runBlocking {
        val dir = java.nio.file.Files.createTempDirectory("gc").toFile()
        val file = File(dir, "genres-clean.json")
        file.writeText(GenreClean.encode(store()))
        var t = 0L
        var calls = 0
        var down = false
        val seen = mutableListOf<Pair<String, List<Pair<String, String>>>>()
        val inner = fetcher(mapOf("/v1/genres/clean" to clean.replace(""""version":100.0""", """"version":300.0"""), "/v1/genres/albums" to albumsJson(300.0, false, "")), seen)
        val repo = GenreRepository(
            api = RadioApi(OkHttpClient(), baseUrl = { "http://x.invalid" }, auth = { null }), file = file, key = { "k" },
            clock = { 5000 }, elapsed = { t },
            fetch = { p, q -> calls++; if (down) throw java.io.IOException("down"); inner(p, q) },
        )
        repo.load()
        assertEquals(100.0, repo.store.value!!.version, 0.0) // the cache, before any request
        repo.refreshIfStale()
        assertEquals(300.0, repo.store.value!!.version, 0.0)
        assertEquals(300.0, GenreClean.decode(file.readText(), "k")!!.version, 0.0) // written back
        val n = calls
        t += 5 * 60 * 1000
        repo.refreshIfStale()
        assertEquals(n, calls) // within ten minutes: no request
        t += 6 * 60 * 1000
        down = true
        repo.refreshIfStale() // server down: no crash, the store stays
        assertEquals(300.0, repo.store.value!!.version, 0.0)
        assertNotNull(repo.store.value)
        dir.deleteRecursively(); Unit
    }

    @Test fun `genre calls carry the subsonic auth and the since cursor`() {
        val server = MockWebServer()
        server.enqueue(MockResponse().setBody("""{"ready":false}"""))
        server.start()
        val api = RadioApi(OkHttpClient(), baseUrl = { server.url("/").toString() }, auth = { mapOf("u" to "me", "t" to "tok", "s" to "salt") })
        val r = runBlocking { api.genresJson("/v1/genres/albums", listOf("since" to "100", "limit" to "2000")) }
        assertEquals("false", r["ready"].toString())
        val path = server.takeRequest().path!!
        assertTrue(path.startsWith("/v1/genres/albums?"))
        for (p in listOf("u=me", "t=tok", "s=salt", "since=100", "limit=2000")) assertTrue("$p in $path", p in path)
        server.shutdown()
    }
}
