package dev.dickey.stereo.api

import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class SubsonicClientTest {

    private lateinit var server: MockWebServer
    private lateinit var client: SubsonicClient

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start()
        client = SubsonicClient(
            serverUrl = server.url("/").toString(),
            username = "testuser",
            password = "testpass",
        )
    }

    @After
    fun tearDown() {
        server.shutdown()
    }

    @Test
    fun `auth params are present`() = runTest {
        server.enqueue(MockResponse().setBody(okPing()))
        client.ping()

        val request = server.takeRequest()
        val path = request.requestUrl!!
        assertEquals("/rest/ping", path.encodedPath)
        assertEquals("testuser", path.queryParameter("u"))
        assertEquals("1.16.1", path.queryParameter("v"))
        assertEquals("Stereo Android", path.queryParameter("c"))
        assertEquals("json", path.queryParameter("f"))
        val salt = path.queryParameter("s")
        assertTrue("salt must be present", !salt.isNullOrBlank())
        assertEquals(SubsonicClient.md5Hex("testpass" + salt), path.queryParameter("t"))
    }

    @Test
    fun `ping ok`() = runTest {
        server.enqueue(MockResponse().setBody(okPing()))
        assertTrue(client.ping())
    }

    @Test
    fun `getArtists parses`() = runTest {
        val body = """
            {"subsonic-response": {
              "status": "ok", "version": "1.16.1",
              "artists": {
                "index": [
                  {"name": "Radiohead", "artist": [
                    {"id": "ar1", "name": "Radiohead", "albumCount": 3, "coverArt": "cv1"}
                  ]}
                ]
              }
            }}
        """.trimIndent()
        server.enqueue(MockResponse().setBody(body))

        val artists = client.getArtists()
        assertEquals(1, artists.index.size)
        assertEquals("Radiohead", artists.index[0].name)
        val artist = artists.index[0].artist.single()
        assertEquals("ar1", artist.id)
        assertEquals(3, artist.albumCount)
        assertEquals("cv1", artist.coverArt)
    }

    @Test
    fun `error status throws`() = runTest {
        val body = """
            {"subsonic-response": {
              "status": "failed",
              "error": {"code": 40, "message": "not found"}
            }}
        """.trimIndent()
        server.enqueue(MockResponse().setBody(body))

        try {
            client.getArtist("nope")
            throw AssertionError("expected SubsonicException")
        } catch (e: SubsonicException) {
            assertEquals(40, e.code)
            assertTrue(e.message!!.contains("not found"))
        }
    }

    @Test
    fun `stream url carries token auth`() {
        val url = client.streamUrl("so1").toHttpUrl()
        assertEquals("/rest/stream", url.encodedPath)
        assertEquals("so1", url.queryParameter("id"))
        val salt = url.queryParameter("s")
        assertTrue("salt must be present", !salt.isNullOrBlank())
        assertEquals(SubsonicClient.md5Hex("testpass" + salt), url.queryParameter("t"))
    }

    @Test
    fun `createPlaylist sends name and every song`() = runTest {
        server.enqueue(MockResponse().setBody("""{"subsonic-response": {"status": "ok", "playlist": {"id": "pl1", "name": "Drive", "songCount": 2}}}"""))
        val pl = client.createPlaylist("Drive", listOf("a", "b"))
        val url = server.takeRequest().requestUrl!!
        assertEquals("/rest/createPlaylist", url.encodedPath)
        assertEquals("Drive", url.queryParameter("name"))
        assertEquals(listOf("a", "b"), url.queryParameterValues("songId"))
        assertEquals("pl1", pl?.id)
    }

    @Test
    fun `updatePlaylist adds, removes and renames`() = runTest {
        server.enqueue(MockResponse().setBody(okPing()))
        client.updatePlaylist("pl1", name = "New", addSongIds = listOf("x"), removeIndexes = listOf(3, 0))
        val url = server.takeRequest().requestUrl!!
        assertEquals("/rest/updatePlaylist", url.encodedPath)
        assertEquals("pl1", url.queryParameter("playlistId"))
        assertEquals("New", url.queryParameter("name"))
        assertEquals(listOf("x"), url.queryParameterValues("songIdToAdd"))
        assertEquals(listOf("3", "0"), url.queryParameterValues("songIndexToRemove"))
    }

    @Test
    fun `star and unstar send the song id`() = runTest {
        server.enqueue(MockResponse().setBody(okPing()))
        server.enqueue(MockResponse().setBody(okPing()))
        client.star("s1")
        client.unstar("s1")

        val star = server.takeRequest().requestUrl!!
        assertEquals("/rest/star", star.encodedPath)
        assertEquals("s1", star.queryParameter("id"))
        val unstar = server.takeRequest().requestUrl!!
        assertEquals("/rest/unstar", unstar.encodedPath)
        assertEquals("s1", unstar.queryParameter("id"))
    }

    @Test
    fun `star surfaces a server error`() = runTest {
        server.enqueue(MockResponse().setBody("""{"subsonic-response":{"status":"failed","version":"1.16.1","error":{"code":70,"message":"gone"}}}"""))
        try {
            client.star("s1")
            org.junit.Assert.fail("expected SubsonicException")
        } catch (e: SubsonicException) {
            assertEquals(70, e.code)
        }
    }

    @Test
    fun `song parses sampling rate and starred`() {
        val song = Json { ignoreUnknownKeys = true }.decodeFromString(
            Song.serializer(),
            """{"id":"1","suffix":"flac","samplingRate":44100,"starred":"2024-01-01T00:00:00Z"}""",
        )
        assertEquals(44100, song.samplingRate)
        assertTrue(song.starred != null)
    }

    @Test
    fun `song parses the OpenSubsonic replayGain object`() {
        val song = Json { ignoreUnknownKeys = true }.decodeFromString(
            Song.serializer(),
            """{"id":"1","replayGain":{"trackGain":-6.5,"albumGain":-7.2,"trackPeak":0.98,"albumPeak":1,"baseGain":0,"fallbackGain":-4}}""",
        )
        assertEquals(-6.5, song.replayGain!!.trackGain!!, 1e-9)
        assertEquals(-4.0, song.replayGain!!.fallbackGain!!, 1e-9)
        assertEquals(null, Json { ignoreUnknownKeys = true }.decodeFromString(Song.serializer(), """{"id":"2"}""").replayGain)
    }

    @Test
    fun `deletePlaylist sends the id`() = runTest {
        server.enqueue(MockResponse().setBody(okPing()))
        client.deletePlaylist("pl1")
        val url = server.takeRequest().requestUrl!!
        assertEquals("/rest/deletePlaylist", url.encodedPath)
        assertEquals("pl1", url.queryParameter("id"))
    }

    @Test
    fun `getSong sends the id and parses the song`() = runTest {
        server.enqueue(MockResponse().setBody("""{"subsonic-response":{"status":"ok","song":{"id":"s9","title":"T","artistId":"ar1"}}}"""))
        val song = client.getSong("s9")
        val url = server.takeRequest().requestUrl!!
        assertEquals("/rest/getSong", url.encodedPath)
        assertEquals("s9", url.queryParameter("id"))
        assertEquals("ar1", song.artistId)
    }

    private fun okPing() =
        """{"subsonic-response": {"status": "ok", "version": "1.16.1"}}"""

    @Test
    fun `getAlbumList2 sends offset genre and year range`() = runTest {
        server.enqueue(MockResponse().setBody("""{"subsonic-response":{"status":"ok","albumList2":{"album":[{"id":"a1","name":"A","playCount":3,"genre":"Rock"}]}}}"""))
        val list = client.getAlbumList2("byYear", 40, offset = 80, genre = "Rock", fromYear = 3000, toYear = 0)
        val url = server.takeRequest().requestUrl!!
        assertEquals("byYear", url.queryParameter("type"))
        assertEquals("80", url.queryParameter("offset"))
        assertEquals("Rock", url.queryParameter("genre"))
        assertEquals("3000", url.queryParameter("fromYear"))
        assertEquals("0", url.queryParameter("toYear"))
        assertEquals(3, list.album.single().playCount)
    }

    @Test
    fun `getGenres getStarred2 and getRandomSongs parse`() = runTest {
        server.enqueue(MockResponse().setBody("""{"subsonic-response":{"status":"ok","genres":{"genre":[{"songCount":12,"albumCount":2,"value":"Emo"}]}}}"""))
        assertEquals(12, client.getGenres().single().songCount)
        server.enqueue(MockResponse().setBody("""{"subsonic-response":{"status":"ok","starred2":{"song":[{"id":"s1","playCount":4,"played":"2024-01-02T03:04:05Z"}]}}}"""))
        assertEquals("2024-01-02T03:04:05Z", client.getStarred2().song.single().played)
        server.enqueue(MockResponse().setBody("""{"subsonic-response":{"status":"ok","randomSongs":{"song":[{"id":"s2"}]}}}"""))
        assertEquals("s2", client.getRandomSongs(10, genre = "Emo").single().id)
        server.takeRequest(); server.takeRequest()
        val url = server.takeRequest().requestUrl!!
        assertEquals("/rest/getRandomSongs", url.encodedPath)
        assertEquals("Emo", url.queryParameter("genre"))
        assertEquals("10", url.queryParameter("size"))
    }

    @Test
    fun `savePlayQueue posts ids in order as a form with the current song and position`() = runTest {
        server.enqueue(MockResponse().setBody(okPing()))
        client.savePlayQueue(listOf("a", "b", "c"), "b", 134_500)
        val r = server.takeRequest()
        assertEquals("POST", r.method)
        assertEquals("/rest/savePlayQueue", r.requestUrl!!.encodedPath)
        assertEquals("Stereo Android", r.requestUrl!!.queryParameter("c"))
        assertEquals("id=a&id=b&id=c&current=b&position=134500", r.body.readUtf8())
    }

    @Test
    fun `getPlayQueue parses entries, current, position and who changed it`() = runTest {
        server.enqueue(
            MockResponse().setBody(
                """{"subsonic-response":{"status":"ok","version":"1.16.1","playQueue":{"entry":[{"id":"s1","title":"One","artist":"A"},{"id":"s2","title":"Two","artist":"A","suffix":"flac","bitRate":871}],
                "current":"s2","position":134000,"username":"u","changed":"2026-12-07T10:00:00.123456789Z","changedBy":"Stereo Desktop"}}}""",
            ),
        )
        val q = client.getPlayQueue()!!
        assertEquals(listOf("s1", "s2"), q.entries.map { it.id })
        assertEquals(871, q.entries[1].bitRate)
        assertEquals("s2", q.currentId)
        assertEquals(134_000L, q.positionMs)
        assertEquals("Stereo Desktop", q.changedBy)
        assertEquals(java.time.Instant.parse("2026-12-07T10:00:00.123456789Z"), q.changed)
    }

    @Test
    fun `no saved queue is null`() = runTest {
        server.enqueue(MockResponse().setBody(okPing()))
        assertEquals(null, client.getPlayQueue())
        server.enqueue(MockResponse().setBody("""{"subsonic-response":{"status":"ok","version":"1.16.1","playQueue":{}}}"""))
        assertEquals(null, client.getPlayQueue())
    }

    @Test
    fun `long queues are cut to 500 ids around the current song`() {
        val ids = (0 until 2000).map { "s$it" }
        val w = PlayQueueWindow.around(ids, "s1500", 500)
        assertEquals(500, w.size)
        assertTrue("s1500" in w)
        assertEquals(ids.subList(1400, 1900), w)
        assertEquals(ids.subList(0, 500), PlayQueueWindow.around(ids, "s3", 500))
        assertEquals(ids.subList(1500, 2000), PlayQueueWindow.around(ids, "s1999", 500))
        assertEquals(listOf("a", "b"), PlayQueueWindow.around(listOf("a", "b"), "b", 500))
    }
}