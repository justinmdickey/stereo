package dev.dickey.stereo.playback

import dev.dickey.stereo.stats.PlaysReply
import dev.dickey.stereo.stats.RejectedPlay
import dev.dickey.stereo.stats.StatsContext
import dev.dickey.stereo.stats.StatsEvent
import dev.dickey.stereo.stats.StatsHttpException
import dev.dickey.stereo.stats.StatsJson
import dev.dickey.stereo.stats.StatsSnapshot
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException
import java.nio.file.Files

class StatsOutboxTest {
    private fun tmp() = File(Files.createTempDirectory("so").toFile(), "pending.json")

    private fun event(id: String, ms: Long = 40_000, reason: String? = "finished", track: String = "t-$id", duration: Long? = 200_000) = StatsEvent(
        id = id, trackId = track, startedAt = "2026-12-07T21:46:12Z", tzOffsetMin = -300, msPlayed = ms, durationMs = duration,
        endReason = reason, appVersion = "0.11.0", snapshot = StatsSnapshot(title = "Song", artist = "Artist", album = "Album"),
    )

    // ---- event JSON ----

    @Test fun `event json uses the server field names and leaves out what is unknown`() {
        val e = event("abc", ms = 187_400).copy(context = StatsContext("album", "al-1", "Dandelion"), shuffle = true)
        val o = StatsJson.parseToJsonElement(StatsJson.encodeToString(StatsEvent.serializer(), e)).jsonObject
        assertEquals("abc", o["id"]!!.jsonPrimitive.content)
        assertEquals("t-abc", o["track_id"]!!.jsonPrimitive.content)
        assertEquals("2026-12-07T21:46:12Z", o["started_at"]!!.jsonPrimitive.content)
        assertEquals(-300, o["tz_offset_min"]!!.jsonPrimitive.int)
        assertEquals(187_400, o["ms_played"]!!.jsonPrimitive.int)
        assertEquals("finished", o["end_reason"]!!.jsonPrimitive.content)
        assertEquals("Stereo Android", o["client"]!!.jsonPrimitive.content)
        assertEquals("album", (o["context"] as JsonObject)["type"]!!.jsonPrimitive.content)
        assertEquals("Song", (o["snapshot"] as JsonObject)["title"]!!.jsonPrimitive.content)
        assertFalse("no nulls on the wire", StatsJson.encodeToString(StatsEvent.serializer(), event("x").copy(context = null)).contains("null"))
        assertNull(StatsJson.parseToJsonElement(StatsJson.encodeToString(StatsEvent.serializer(), event("x"))).jsonObject["context"])
    }

    @Test fun `the recorder stamps the device offset for negative, positive and half hour zones`() = runTest {
        for ((offset, expected) in listOf(-300 to -300, 540 to 540, 330 to 330, -210 to -210, 345 to 345)) {
            val ops = ArrayDeque<suspend () -> Unit>()
            val store = PendingPlayStore(tmp())
            val r = PlayReporter(store, send = { _, _ -> }, account = { "me" })
            val rec = ListenRecorder(r, post = { ops.add(it) }, monoMs = { 0 }, wallMs = { 1_796_679_972_000L }, offsetMin = { offset }, newId = { "id-$offset" }, appVersion = "0.11.0")
            rec.onSong(ListenSong("s1", "T", "A", "Al", "alb", "art", 200_000), "replaced", true, { null }, false) { false }
            while (ops.isNotEmpty()) ops.removeFirst()()
            val e = store.load().single().stats!!
            assertEquals(expected, e.tzOffsetMin)
            assertEquals("2026-12-07T21:46:12Z", e.startedAt)
        }
    }

    @Test fun `the zone offset is DST aware`() {
        val ny = java.util.TimeZone.getTimeZone("America/New_York")
        assertEquals(-300, ny.getOffset(java.time.Instant.parse("2026-12-07T21:46:12Z").toEpochMilli()) / 60_000)
        assertEquals(-240, ny.getOffset(java.time.Instant.parse("2026-07-07T21:46:12Z").toEpochMilli()) / 60_000)
    }

    // ---- recorder timing ----

    @Test fun `audio time excludes pauses, a short listen leaves no event, updates come every 15 s`() = runTest {
        var mono = 0L
        val ops = ArrayDeque<suspend () -> Unit>()
        val store = PendingPlayStore(tmp())
        val reporter = PlayReporter(store, send = { _, _ -> }, account = { "me" })
        var n = 0
        val rec = ListenRecorder(reporter, post = { ops.add(it) }, monoMs = { mono }, newId = { "L${n++}" })
        suspend fun drain() { while (ops.isNotEmpty()) ops.removeFirst()() }
        val song = ListenSong("s1", "T", "A", "Al", null, null, 100_000)
        rec.onSong(song, "replaced", false, { null }, false) { false }
        assertNull("a paused song has no listen yet", rec.currentUuid)
        rec.onPlaying(true, { null }, false) { false }
        mono += 10_000; rec.tick(); drain()
        assertEquals(0, store.load().single().stats!!.msPlayed) // not 15 s yet
        mono += 6_000; rec.tick(); drain()
        assertEquals(16_000, store.load().single().stats!!.msPlayed)
        rec.onPlaying(false, { null }, false) { false }
        mono += 600_000 // a long pause
        rec.onPlaying(true, { null }, false) { false }
        mono += 4_000
        rec.close("skipped"); drain()
        val row = store.load().single()
        assertEquals(20_000, row.stats!!.msPlayed)
        assertEquals("skipped", row.stats!!.endReason)
        assertFalse(row.open)
        // one second of audio: no event, no row
        rec.onSong(song, "replaced", true, { null }, false) { false }
        mono += 1_000; rec.close("skipped"); drain()
        assertEquals(1, store.load().size)
    }

    @Test fun `a dj break is never recorded`() = runTest {
        val ops = ArrayDeque<suspend () -> Unit>()
        val store = PendingPlayStore(tmp())
        val rec = ListenRecorder(PlayReporter(store, { _, _ -> }, { "me" }), post = { ops.add(it) })
        rec.onSong(ListenSong("dj:42", "Break", null, null, null, null, 9_000), "replaced", true, { null }, false) { false }
        assertTrue(ops.isEmpty())
        assertNull(rec.currentUuid)
    }

    // ---- outbox flags and retry ----

    @Test fun `a skip at 20 percent is a stats event but not a scrobble`() = runTest {
        val store = PendingPlayStore(tmp())
        val scrobbles = mutableListOf<String>()
        val batches = mutableListOf<List<String>>()
        val r = PlayReporter(store, send = { id, _ -> scrobbles += id }, account = { "me" }, sendStats = { ev -> batches += ev.map { it.id }; PlaysReply(accepted = ev.map { it.id }) })
        r.begin(event("a", ms = 0, reason = null))
        r.end("a", 40_000, "skipped")
        r.flush()
        assertTrue(scrobbles.isEmpty())
        assertEquals(listOf(listOf("a")), batches)
        assertTrue("both done: row removed", store.load().isEmpty())
    }

    @Test fun `flags are independent and the row stays until both are done`() = runTest {
        val store = PendingPlayStore(tmp())
        var scrobbleOnline = false
        var statsOnline = true
        val sentScrobbles = mutableListOf<String>()
        val r = PlayReporter(
            store,
            send = { id, _ -> if (!scrobbleOnline) throw IOException("down"); sentScrobbles += id },
            account = { "me" },
            sendStats = { ev -> if (!statsOnline) throw IOException("down"); PlaysReply(accepted = ev.map { it.id }) },
        )
        r.begin(event("a", ms = 0, reason = null))
        r.end("a", 150_000, "finished")
        r.scrobbled("a", "t-a")
        r.flush()
        val left = store.load().single()
        assertTrue("stats went out", left.statsDone)
        assertFalse("scrobble still waits", left.scrobbleDone)
        scrobbleOnline = true
        r.flush()
        assertEquals(listOf("t-a"), sentScrobbles)
        assertTrue(store.load().isEmpty())
        // and the other way round
        scrobbleOnline = true; statsOnline = false
        r.begin(event("b", ms = 0, reason = null)); r.end("b", 150_000, "finished"); r.scrobbled("b", "t-b")
        r.flush()
        val l2 = store.load().single()
        assertTrue(l2.scrobbleDone); assertFalse(l2.statsDone)
        statsOnline = true
        r.flush()
        assertTrue(store.load().isEmpty())
    }

    @Test fun `offline keeps, back online sends once, accepted removes`() = runTest {
        val store = PendingPlayStore(tmp())
        var online = false
        val sent = mutableListOf<String>()
        val r = PlayReporter(store, send = { _, _ -> }, account = { "me" }, sendStats = { ev ->
            if (!online) throw IOException("offline"); sent += ev.map { it.id }; PlaysReply(accepted = ev.map { it.id })
        })
        for (i in 1..3) { r.begin(event("e$i", ms = 0, reason = null)); r.end("e$i", 31_000, "finished") }
        r.flush()
        assertEquals(3, store.load().size)
        online = true
        r.flush(); r.flush()
        assertEquals(listOf("e1", "e2", "e3"), sent)
        assertTrue(store.load().isEmpty())
    }

    @Test fun `duplicate dropped and rejected are all done, an id the reply omits is kept`() = runTest {
        val store = PendingPlayStore(tmp())
        val r = PlayReporter(store, send = { _, _ -> }, account = { "me" }, sendStats = {
            PlaysReply(duplicate = listOf("d"), dropped = listOf("x"), rejected = listOf(RejectedPlay("r", "bad")), accepted = listOf("a"))
        })
        for (id in listOf("a", "d", "x", "r", "z")) { r.begin(event(id, ms = 0, reason = null)); r.end(id, 31_000, "finished") }
        r.flush()
        assertEquals(listOf("z"), store.load().map { it.uuid })
    }

    @Test fun `transient errors keep, a 400 drops the batch, 401 404 429 503 are retried`() = runTest {
        for (code in listOf(401, 404, 408, 429, 500, 503)) assertTrue("$code", PendingPlayQueue.worthRetrying(StatsHttpException(code)))
        for (code in listOf(400, 413, 422)) assertFalse("$code", PendingPlayQueue.worthRetrying(StatsHttpException(code)))
        val store = PendingPlayStore(tmp())
        var fail: Exception = StatsHttpException(503)
        val r = PlayReporter(store, send = { _, _ -> }, account = { "me" }, sendStats = { throw fail })
        r.begin(event("a", ms = 0, reason = null)); r.end("a", 31_000, "finished")
        r.flush()
        assertEquals(1, store.load().size)
        fail = StatsHttpException(422)
        r.flush()
        assertTrue(store.load().isEmpty())
    }

    @Test fun `a killed app leaves the play with its last time as app_closed`() = runTest {
        val file = tmp()
        val store = PendingPlayStore(file)
        PlayReporter(store, { _, _ -> }, { "me" }).apply { begin(event("a", ms = 0, reason = null)); update("a", 95_000); begin(event("b", ms = 0, reason = null)); update("b", 900) }
        // a new process: a fresh reporter on the same file
        val sent = mutableListOf<StatsEvent>()
        val r = PlayReporter(PendingPlayStore(file), { _, _ -> }, { "me" }, sendStats = { ev -> sent += ev; PlaysReply(accepted = ev.map { it.id }) })
        r.flush()
        assertEquals(1, sent.size)
        assertEquals(95_000, sent[0].msPlayed)
        assertEquals("app_closed", sent[0].endReason)
        assertTrue(PendingPlayStore(file).load().isEmpty())
    }

    @Test fun `events for another account are never sent to this one`() = runTest {
        val store = PendingPlayStore(tmp())
        var acct = "old"
        val sent = mutableListOf<String>()
        val r = PlayReporter(store, { _, _ -> }, { acct }, sendStats = { ev -> sent += ev.map { it.id }; PlaysReply(accepted = ev.map { it.id }) })
        r.begin(event("a", ms = 0, reason = null)); r.end("a", 31_000, "finished")
        acct = "me"
        r.begin(event("b", ms = 0, reason = null)); r.end("b", 31_000, "finished")
        r.flush()
        assertEquals(listOf("b"), sent)
        assertTrue(store.load().isEmpty())
    }

    @Test fun `old rows from before stats still load as plain scrobbles`() {
        val file = tmp()
        file.writeText("""[{"id":"s1","timeMs":1700000000000,"account":"me"}]""")
        val p = PendingPlayStore(file).load().single()
        assertTrue(p.scrobblePending)
        assertFalse(p.statsPending)
        assertEquals("s1@1700000000000", p.key)
    }

    @Test fun `unsynced events are the closed ones still waiting for this account`() = runTest {
        val store = PendingPlayStore(tmp())
        val r = PlayReporter(store, { _, _ -> }, { "me" }) // no stats service wired: kept
        r.begin(event("a", ms = 0, reason = null)); r.end("a", 31_000, "finished")
        r.begin(event("b", ms = 0, reason = null)) // still open
        assertEquals(listOf("a"), r.unsyncedStats("me").map { it.id })
        assertTrue(r.unsyncedStats("other").isEmpty())
    }

    @Test fun `the queue holds 2000 events, oldest go`() {
        var q = emptyList<PendingPlay>()
        repeat(PendingPlayQueue.MAX + 3) { q = PendingPlayQueue.add(q, PendingPlay("t", it.toLong(), "me", uuid = "u$it", scrobbleDue = false, stats = event("u$it"))) }
        assertEquals(2000, q.size)
        assertEquals("u3", q.first().uuid)
    }
}
