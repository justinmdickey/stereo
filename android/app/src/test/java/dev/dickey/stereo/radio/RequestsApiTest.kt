package dev.dickey.stereo.radio

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test

class RequestsApiTest {
    private lateinit var server: MockWebServer
    private lateinit var api: RadioApi

    @Before fun setUp() {
        server = MockWebServer().also { it.start() }
        api = RadioApi(OkHttpClient(), { server.url("/").toString() }, { mapOf("u" to "ann", "t" to "tok", "s" to "salt") })
    }

    @After fun tearDown() = server.shutdown()

    @Test fun `search sends q with u t s`() = runBlocking {
        server.enqueue(MockResponse().setBody("""{"artists":[{"mbid":"a1","name":"Salt Lines"}],"albums":[]}"""))
        val r = api.requestSearch("salt lines")
        assertEquals("Salt Lines", r.artists.single().name)
        val req = server.takeRequest()
        assertEquals("/v1/requests/search", req.requestUrl!!.encodedPath)
        assertEquals("salt lines", req.requestUrl!!.queryParameter("q"))
        assertEquals("ann", req.requestUrl!!.queryParameter("u"))
        assertEquals("tok", req.requestUrl!!.queryParameter("t"))
        assertEquals("salt", req.requestUrl!!.queryParameter("s"))
    }

    @Test fun `list asks refresh only when told`() = runBlocking {
        server.enqueue(MockResponse().setBody("""{"now":5,"items":[]}"""))
        server.enqueue(MockResponse().setBody("""{"now":6,"items":[]}"""))
        api.requests()
        assertEquals(null, server.takeRequest().requestUrl!!.queryParameter("refresh"))
        assertEquals(6L, api.requests(refresh = true).now)
        assertEquals("true", server.takeRequest().requestUrl!!.queryParameter("refresh"))
    }

    @Test fun `add posts the body with auth in the query`() = runBlocking {
        server.enqueue(MockResponse().setBody("""{"ids":["x"],"created":true,"already":false,"lidarr":"added"}"""))
        val body = Requests.artistBody("a1", "Salt Lines", ReqMonitor.NEW, emptyList())
        val r = api.requestArtistAdd(body)
        assertEquals(listOf("x"), r.ids)
        val req = server.takeRequest()
        assertEquals("POST", req.method)
        assertEquals("/v1/requests/artist", req.requestUrl!!.encodedPath)
        assertEquals("ann", req.requestUrl!!.queryParameter("u"))
        assertTrue(req.body.readUtf8().contains("\"monitor\":\"new\""))
    }

    @Test fun `retry and dismiss hit the item path`() = runBlocking {
        server.enqueue(MockResponse().setBody("{}"))
        server.enqueue(MockResponse().setBody("{}"))
        api.requestRetry("alb:1")
        api.requestDismiss("alb:1")
        assertEquals("/v1/requests/alb:1/retry", server.takeRequest().requestUrl!!.encodedPath)
        assertEquals("/v1/requests/alb:1/dismiss", server.takeRequest().requestUrl!!.encodedPath)
    }

    @Test fun `503 and 502 surface as RadioHttpException`() = runBlocking {
        for (code in listOf(503, 502)) {
            server.enqueue(MockResponse().setResponseCode(code).setBody("""{"detail":"x"}"""))
            try {
                api.requestAlbumAdd(JsonObject(emptyMap())); fail()
            } catch (e: RadioHttpException) {
                assertEquals(code, e.code)
            }
        }
    }
}
