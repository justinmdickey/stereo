package dev.dickey.stereo.api

import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.OkHttpClient
import okhttp3.Request
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

class PlaceholderCoverFilterTest {
    private val server = MockWebServer()
    private val placeholder = ByteArray(300) { (it * 7).toByte() }
    private val client = OkHttpClient.Builder()
        .addInterceptor(PlaceholderCoverFilter(mapOf(placeholder.size to PlaceholderCoverFilter.sha256(placeholder))))
        .build()

    @Before fun start() = server.start()
    @After fun stop() = server.shutdown()

    private fun fetch(path: String, body: ByteArray): Pair<Int, Int> {
        server.enqueue(MockResponse().setBody(Buffer().write(body)))
        client.newCall(Request.Builder().url(server.url(path)).build()).execute().use {
            return it.code to it.body.bytes().size
        }
    }

    @Test fun placeholderBecomes404() {
        assertEquals(404 to 0, fetch("/rest/getCoverArt?id=al-1", placeholder))
    }

    @Test fun realCoverPassesThrough() {
        val cover = ByteArray(5000) { 1 }
        assertEquals(200 to 5000, fetch("/rest/getCoverArt?id=al-2", cover))
    }

    @Test fun sameSizeDifferentBytesPassesThrough() {
        val lookalike = placeholder.copyOf().also { it[0] = 99 }
        assertEquals(200 to 300, fetch("/rest/getCoverArt?id=al-3", lookalike))
    }

    @Test fun otherEndpointsUntouched() {
        assertEquals(200 to 300, fetch("/rest/stream?id=s-1", placeholder))
    }
}
