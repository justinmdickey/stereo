package dev.dickey.stereo.radio

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.ConnectException
import java.net.UnknownHostException

class RadioSeedTest {
    private val auth = mapOf("u" to "me", "t" to "tok", "s" to "salt")

    private fun api(server: MockWebServer) =
        RadioApi(OkHttpClient(), baseUrl = { server.url("/").toString() }, auth = { auth })

    @Test fun `seeded create sends seed and no vibe, and reads the title`() {
        val server = MockWebServer()
        server.enqueue(MockResponse().setBody("""{"station_id":"ab12","vibe":null,"title":"The Killers Radio","source":{"type":"artist","id":"ar-1"}}"""))
        server.start()
        val resp = runBlocking { api(server).createStation(null, RadioSeed("artist", "ar-1")) }
        assertEquals("The Killers Radio", resp.title)
        assertEquals("ab12", resp.station_id)
        val req = server.takeRequest()
        assertEquals("/v1/stations", req.path!!.substringBefore('?'))
        val body = Json.parseToJsonElement(req.body.readUtf8()).jsonObject
        assertEquals("artist", body["seed"]!!.jsonObject["type"]!!.jsonPrimitive.content)
        assertEquals("ar-1", body["seed"]!!.jsonObject["id"]!!.jsonPrimitive.content)
        assertFalse(body.containsKey("vibe"))
        assertTrue(body.containsKey("subsonic"))
        server.shutdown()
    }

    @Test fun `vibe create is unchanged and legacy response has no title`() {
        val server = MockWebServer()
        server.enqueue(MockResponse().setBody("""{"station_id":"x","vibe":"rock","title":null,"source":null}"""))
        server.start()
        val resp = runBlocking { api(server).createStation("rock") }
        assertNull(resp.title)
        val body = Json.parseToJsonElement(server.takeRequest().body.readUtf8()).jsonObject
        assertEquals("rock", body["vibe"]!!.jsonPrimitive.content)
        assertFalse(body.containsKey("seed"))
        server.shutdown()
    }

    @Test fun `a 404 surfaces with its code`() {
        val server = MockWebServer()
        server.enqueue(MockResponse().setResponseCode(404))
        server.start()
        val e = runCatching { runBlocking { api(server).createStation(null, RadioSeed("album", "al-none")) } }.exceptionOrNull()
        assertTrue(e is RadioHttpException)
        assertEquals(404, (e as RadioHttpException).code)
        server.shutdown()
    }

    @Test fun `error text for an unreachable server is plain`() {
        assertEquals("Could not reach the radio station", seedErrorMessage(UnknownHostException("x")))
        assertEquals("Could not reach the radio station", seedErrorMessage(ConnectException("x")))
        assertEquals("HTTP 500", seedErrorMessage(RadioHttpException(500)))
    }
}
