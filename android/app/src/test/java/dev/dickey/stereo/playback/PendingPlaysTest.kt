package dev.dickey.stereo.playback

import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.api.SubsonicException
import kotlinx.coroutines.test.runTest
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException
import java.nio.file.Files

class PendingPlaysTest {
    private fun tmp() = File(Files.createTempDirectory("pp").toFile(), "pending.json")

    @Test fun `a play keeps its original time through the file and the retry`() = runTest {
        val file = tmp()
        var clock = 1_700_000_000_123L
        var online = false
        val sent = mutableListOf<Pair<String, Long>>()
        fun reporter() = PlayReporter(
            PendingPlayStore(file),
            send = { id, t -> if (!online) throw IOException("offline"); sent += id to t },
            account = { "acct" }, now = { clock },
        )
        reporter().report("song1")
        clock += 600_000
        reporter().report("song2") // a fresh reporter each time: the queue really comes back from disk
        assertEquals(2, PendingPlayStore(file).load().size)
        assertTrue(sent.isEmpty())
        clock += 3_600_000 // sent an hour later, once online
        online = true
        reporter().flush()
        assertEquals(listOf("song1" to 1_700_000_000_123L, "song2" to 1_700_000_600_123L), sent)
        assertEquals(0, PendingPlayStore(file).load().size)
    }

    @Test fun `the original time is the time parameter of the scrobble request`() = runTest {
        val server = MockWebServer().also { it.start() }
        try {
            val client = SubsonicClient(server.url("/").toString(), "u", "p")
            server.enqueue(MockResponse().setBody("""{"subsonic-response":{"status":"ok","version":"1.16.1"}}"""))
            client.scrobble("abc", submission = true, timeMs = 1_700_000_000_123L)
            val url = server.takeRequest().requestUrl!!
            assertEquals("scrobble", url.encodedPath.substringAfterLast('/'))
            assertEquals("abc", url.queryParameter("id"))
            assertEquals("true", url.queryParameter("submission"))
            assertEquals("1700000000123", url.queryParameter("time"))
        } finally { server.shutdown() }
    }

    @Test fun `plays for another account are never sent to this one`() = runTest {
        val store = PendingPlayStore(tmp())
        store.save(listOf(PendingPlay("a", 1, "old"), PendingPlay("b", 2, "me")))
        val sent = mutableListOf<String>()
        PlayReporter(store, send = { id, _ -> sent += id }, account = { "me" }, now = { 100L }).flush()
        assertEquals(listOf("b"), sent)
        assertTrue(store.load().isEmpty())
    }

    @Test fun `signed out keeps everything`() = runTest {
        val store = PendingPlayStore(tmp())
        store.save(listOf(PendingPlay("a", 1, "me")))
        PlayReporter(store, send = { _, _ -> error("must not send") }, account = { "" }).flush()
        assertEquals(1, store.load().size)
    }

    @Test fun `a final refusal is dropped, a network error kept`() {
        assertTrue(PendingPlayQueue.worthRetrying(IOException()))
        assertTrue(PendingPlayQueue.worthRetrying(SubsonicException(-1, "HTTP 503")))
        assertTrue(PendingPlayQueue.worthRetrying(SubsonicException(-1, "HTTP 429")))
        assertFalse(PendingPlayQueue.worthRetrying(SubsonicException(-1, "HTTP 404")))
        assertFalse(PendingPlayQueue.worthRetrying(SubsonicException(70, "not found")))
    }

    @Test fun `queue is capped, oldest dropped, duplicates ignored`() {
        var q = emptyList<PendingPlay>()
        repeat(PendingPlayQueue.MAX + 5) { q = PendingPlayQueue.add(q, PendingPlay("s", it.toLong())) }
        assertEquals(PendingPlayQueue.MAX, q.size)
        assertEquals(5L, q.first().timeMs)
        assertEquals(q, PendingPlayQueue.add(q, q.last()))
    }

    @Test fun `rows older than 30 days are pruned, newer ones keep order`() {
        val now = 100L * 24 * 60 * 60 * 1000
        val old = PendingPlay("a", now - PendingPlayQueue.MAX_AGE_MS - 1)
        val edge = PendingPlay("b", now - PendingPlayQueue.MAX_AGE_MS)
        val fresh = PendingPlay("c", now - 1000)
        assertEquals(listOf(edge, fresh), PendingPlayQueue.prune(listOf(old, edge, fresh), now))
        assertEquals(listOf(fresh), PendingPlayQueue.prune(listOf(fresh), now))
    }
}
