package dev.dickey.stereo.lyrics

import dev.dickey.stereo.lyrics.Origin.Lrclib
import dev.dickey.stereo.lyrics.Origin.Server
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

/** Port of the unit tests in linux/src/lyrics.rs and lyrics_api.rs. */
class LyricsTest {
    private fun l(ms: Long, t: String) = Line(ms, t)

    @Test fun `stamps parse`() {
        assertEquals(12_340L, parseStamp("00:12.34"))
        assertEquals(12_500L, parseStamp("00:12.5"))
        assertEquals(12_050L, parseStamp("00:12.05"))
        assertEquals(62_003L, parseStamp("01:02.003"))
        assertEquals(62_250L, parseStamp("01:02:25"))
        assertEquals(6_000_000L, parseStamp("100:00"))
        assertEquals(62_123L, parseStamp("01:02.12345"))
        assertNull(parseStamp("ar:Someone"))
        assertNull(parseStamp("00:1x"))
    }

    @Test fun `lrc multiple stamps make a line each sorted`() {
        val r = parseLrc("[ti:Song]\n[ar:Band]\n[00:20.00]second\n[00:05.00][00:30.50]chorus\n")
        assertEquals(listOf(l(5000, "chorus"), l(20_000, "second"), l(30_500, "chorus")), r.lines)
    }

    @Test fun `lrc offset shifts and clamps`() {
        assertEquals(listOf(l(0, "a"), l(1500, "b")), parseLrc("[offset:+500]\n[00:00.30]a\n[00:02.00]b").lines)
        assertEquals(listOf(l(2250, "b")), parseLrc("[offset:-250]\n[00:02.00]b").lines)
    }

    @Test fun `lrc length tag and word tags and blank gaps`() {
        val r = parseLrc("﻿[length: 3:30]\r\n[00:01.00]<00:01.00>Hel<00:01.40>lo  there\r\n[00:03.00]\r\nno stamp here\r\n[00:05.00]x < y > z")
        assertEquals(210_000L, r.lengthMs)
        assertEquals(listOf(l(1000, "Hello there"), l(3000, ""), l(5000, "x < y > z")), r.lines)
    }

    @Test fun `lrc equal stamps keep file order and plain text has no lines`() {
        assertEquals(listOf(l(1000, "a"), l(1000, "b")), parseLrc("[00:01.00]a\n[00:01.00]b").lines)
        assertTrue(parseLrc("just words\nmore words").lines.isEmpty())
        val p = fromText("one\r\n\r\ntwo\r\n\r\n", Server)
        assertFalse(p.synced)
        assertEquals(listOf("one", "", "two"), p.lines.map { it.text })
    }

    @Test fun `plain text drops blank lines at both ends`() {
        assertEquals(listOf("a", "", "b"), plainLines("\n\na\n\nb\n\n").map { it.text })
    }

    @Test fun `current line lookup`() {
        val ly = fromText("[00:05.00]a\n[00:10.00]b\n[00:10.00]c\n[00:20.00]d\n[length:0:30]", Server)
        assertNull(currentLine(ly, 0))
        assertNull(currentLine(ly, 4999))
        assertEquals(0, currentLine(ly, 5000))
        assertEquals(0, currentLine(ly, 9999))
        assertEquals(2, currentLine(ly, 10_000))
        assertEquals(3, currentLine(ly, 29_999))
        assertNull(currentLine(ly, 30_000))
        assertNull(currentLine(fromText("plain", Server), 5000))
    }

    @Test fun `display index skips blank gaps`() {
        val ly = fromText("[00:01.00]a\n[00:05.00]\n[00:09.00]b", Server)
        assertNull(displayIndex(ly, null))
        assertEquals(0, displayIndex(ly, 0))
        assertEquals(0, displayIndex(ly, 1))
        assertEquals(2, displayIndex(ly, 2))
        assertNull(displayIndex(fromText("[00:01.00]\n[00:05.00]b", Server), 0))
    }

    @Test fun `server structured prefers synced and applies offset`() {
        val list = listOf(
            Structured(false, 0, listOf(null to "plain")),
            Structured(true, 100, listOf(2000L to "b", 50L to "a")),
        )
        val got = pickStructured(list)!!
        assertTrue(got.synced)
        assertEquals(listOf(l(0, "a"), l(1900, "b")), got.lines)
        assertFalse(pickStructured(list.take(1))!!.synced)
        assertNull(pickStructured(listOf(Structured(true, 0, listOf(1L to " ")))))
        // "synced" with a missing start is plain
        assertFalse(pickStructured(listOf(Structured(true, 0, listOf(null to "x"))))!!.synced)
    }

    private fun q() = Query("so-1", "Mr. Brightside", "The Killers", "Hot Fuss", 222)

    private fun rec(name: String, dur: Double, synced: String?, plain: String?) = LrcRecord(name, dur, false, plain, synced)

    @Test fun `record instrumental then synced then plain`() {
        var r = rec("x", 1.0, "[00:01.00]hi", "hi")
        assertTrue(fromRecord(r)!!.synced)
        r = r.copy(synced = "")
        assertFalse(fromRecord(r)!!.synced)
        r = r.copy(plain = null)
        assertNull(fromRecord(r))
        r = r.copy(instrumental = true)
        assertTrue(fromRecord(r)!!.instrumental)
    }

    @Test fun `search hit needs title and duration and prefers synced`() {
        val hits = listOf(
            rec("Mr Brightside (Live)", 222.0, "[00:01.00]live", null),
            rec("Mr. Brightside", 300.0, "[00:01.00]far", null),
            rec("mr brightside", 223.0, null, "plain"),
            rec("Mr. Brightside", 225.0, "[00:01.00]synced", null),
        )
        val got = bestSearchHit(q(), hits)!!
        assertTrue(got.synced)
        assertEquals("synced", got.lines[0].text)
        assertFalse(bestSearchHit(q(), hits.subList(2, 3))!!.synced)
        assertNull(bestSearchHit(q(), hits.subList(0, 2)))
    }

    /** Scripted answers, and a log of which steps ran. */
    private class Fake(
        var songLyrics: Boolean = true,
        var structured: () -> List<Structured> = { emptyList() },
        var legacy: () -> String? = { null },
        var get: () -> LrcRecord? = { null },
        var search: () -> List<LrcRecord> = { emptyList() },
    ) : Fetch {
        val log = mutableListOf<String>()
        override suspend fun hasSongLyrics(): Boolean { log += "ext"; return songLyrics }
        override suspend fun structured(songId: String): List<Structured> { log += "structured"; return structured() }
        override suspend fun legacy(artist: String, title: String): String? { log += "legacy"; return legacy() }
        override suspend fun lrclibGet(q: Query): LrcRecord? { log += "get"; return get() }
        override suspend fun lrclibSearch(q: Query): List<LrcRecord> { log += "search"; return search() }
    }

    private fun down(): Nothing = throw Transient("offline")

    @Test fun `chain server first and stops`() = runBlocking<Unit> {
        val f = Fake(structured = { listOf(Structured(true, 0, listOf(0L to "hi"))) })
        val got = resolve(f, q()) as Outcome.Found
        assertTrue(got.lyrics.origin == Server && got.lyrics.synced)
        assertEquals(listOf("ext", "structured"), f.log)
    }

    @Test fun `chain skips structured without the extension`() = runBlocking<Unit> {
        val f = Fake(songLyrics = false, legacy = { "[00:01.00]old\n[00:02.00]school" })
        val got = resolve(f, q()) as Outcome.Found
        assertTrue(got.lyrics.synced && got.lyrics.origin == Server)
        assertEquals(listOf("ext", "legacy"), f.log)
    }

    @Test fun `chain falls through to lrclib get then search`() = runBlocking<Unit> {
        val f = Fake(get = { rec("Mr. Brightside", 222.0, "[00:01.00]hi", null) })
        assertEquals(Lrclib, (resolve(f, q()) as Outcome.Found).lyrics.origin)
        assertEquals(listOf("ext", "structured", "legacy", "get"), f.log)

        val f2 = Fake(search = { listOf(rec("Mr. Brightside", 223.0, null, "words")) })
        val got = resolve(f2, q()) as Outcome.Found
        assertTrue(!got.lyrics.synced && got.lyrics.origin == Lrclib)
        assertEquals(listOf("ext", "structured", "legacy", "get", "search"), f2.log)
    }

    @Test fun `chain respects instrumental and empty records`() = runBlocking<Unit> {
        val f = Fake(get = { LrcRecord(trackName = "x", instrumental = true) })
        assertTrue((resolve(f, q()) as Outcome.Found).lyrics.instrumental)
        // a record with neither text nor the flag is a miss, and search runs
        val f2 = Fake(get = { rec("x", 1.0, null, null) })
        assertEquals(Outcome.NotFound, resolve(f2, q()))
        assertEquals("search", f2.log.last())
    }

    @Test fun `chain none vs failed`() = runBlocking<Unit> {
        assertEquals(Outcome.NotFound, resolve(Fake(), q()))
        assertEquals(Outcome.Failed("offline"), resolve(Fake(get = { down() }), q()))
        // a failing step does not stop later sources from finding something
        val f = Fake(structured = { throw Transient("boom") }, legacy = { "words" })
        assertTrue(resolve(f, q()) is Outcome.Found)
    }

    private fun tmp(): File = Files.createTempDirectory("stereo-lyrics-test").toFile()

    @Test fun `cache ttls`() {
        val found = CacheEntry(1000, Lyrics.instrumental(Server))
        assertTrue(found.isFresh(1000 + FOUND_TTL_SECS - 1))
        assertFalse(found.isFresh(1000 + FOUND_TTL_SECS))
        val none = CacheEntry(1000, null)
        assertTrue(none.isFresh(1000 + NONE_TTL_SECS - 1))
        assertFalse(none.isFresh(1000 + NONE_TTL_SECS))
    }

    @Test fun `cache keys differ by account and song`() {
        val d = File("/x")
        assertNotEquals(cachePath(d, "a|u", "so-1"), cachePath(d, "b|u", "so-1"))
        assertNotEquals(cachePath(d, "a|u", "so-1"), cachePath(d, "a|u", "so-2"))
        assertEquals(cachePath(d, "a|u", "so-1"), cachePath(d, "a|u", "so-1"))
    }

    @Test fun `load caches found and none and replays offline`() = runBlocking<Unit> {
        val dir = tmp()
        val path = cachePath(dir, "acct", "so-1")
        val first = loadLyrics(Fake(legacy = { "[00:01.00]hello" }), q(), path, 5000)
        assertTrue(first is Outcome.Found)
        // offline later: a fresh entry answers without any request
        val offline = Fake(structured = { down() })
        assertEquals(first, loadLyrics(offline, q(), path, 6000))
        assertTrue(offline.log.isEmpty())
        // stale and offline: the old lyrics still show
        assertEquals(first, loadLyrics(Fake(get = { down() }), q(), path, 5000 + FOUND_TTL_SECS + 1))

        val path2 = cachePath(dir, "acct", "so-2")
        val nothing = Fake()
        assertEquals(Outcome.NotFound, loadLyrics(nothing, q(), path2, 100))
        val n = nothing.log.size
        assertEquals(Outcome.NotFound, loadLyrics(nothing, q(), path2, 100 + 86_400))
        assertEquals("none is cached for days", n, nothing.log.size)
        assertEquals(Outcome.NotFound, loadLyrics(nothing, q(), path2, 100 + NONE_TTL_SECS))
        assertTrue("and asked again after the retry delay", nothing.log.size > n)

        // a failure is not cached
        val path3 = cachePath(dir, "acct", "so-3")
        assertTrue(loadLyrics(Fake(get = { down() }), q(), path3, 1) is Outcome.Failed)
        assertNull(readCache(path3))
        assertNotNull(readCache(path))
        dir.deleteRecursively()
    }

    @Test fun `structured json parses`() {
        val o = Json.parseToJsonElement("""{"synced": true, "offset": -100, "line": [{"start": 0, "value": "a"}, {"start": 2500, "value": "b"}]}""").jsonObject
        val s = ApiFetch.parseStructured(o)
        assertTrue(s.synced)
        assertEquals(-100L, s.offsetMs)
        assertEquals(listOf<Pair<Long?, String>>(0L to "a", 2500L to "b"), s.lines)
        val p = ApiFetch.parseStructured(Json.parseToJsonElement("""{"synced": false, "line": [{"value": "x"}]}""").jsonObject)
        assertEquals(listOf<Pair<Long?, String>>(null to "x"), p.lines)
    }

    @Test fun `lrclib record json parses`() {
        val o = Json.parseToJsonElement("""{"id": 1, "trackName": "Mr. Brightside", "duration": 222.0, "instrumental": false, "plainLyrics": "a", "syncedLyrics": null}""").jsonObject
        val r = ApiFetch.parseRecord(o)
        assertEquals("Mr. Brightside", r.trackName)
        assertEquals("a", r.plain)
        assertNull(r.synced)
    }

    @Test fun `classify separates none from outage`() = runBlocking<Unit> {
        val none = ApiFetch.classify<String?>(null) { throw dev.dickey.stereo.api.SubsonicException(70, "x") }
        assertNull(none)
        assertNull(ApiFetch.classify<String?>(null) { throw dev.dickey.stereo.api.SubsonicException(-1, "HTTP 404") })
        assertTrue(runCatching { ApiFetch.classify<String?>(null) { throw dev.dickey.stereo.api.SubsonicException(-1, "HTTP 502") } }.exceptionOrNull() is Transient)
        assertTrue(runCatching { ApiFetch.classify<String?>(null) { throw java.io.IOException("timeout") } }.exceptionOrNull() is Transient)
    }
}
