package dev.dickey.stereo.radio

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class RequestsTest {
    private val searchJson = """
        {"artists": [
           {"mbid": "a1", "name": "Salt Lines", "hint": "indie band from Leeds · since 2014", "state": "none", "extra": 1},
           {"mbid": "a2", "name": "Owned Band", "state": "library"},
           {"mbid": "a3", "name": "Asked Band", "state": "requested"}],
         "albums": [
           {"mbid": "b1", "title": "Spare Parts", "artist": "Salt Lines", "artistMbid": "a1", "type": "EP", "year": 2019, "state": "none"},
           {"mbid": "b2", "title": "Owned", "artist": "Owned Band", "state": "library"}],
         "lidarrOk": false, "message": "Lidarr's metadata server is down"}
    """.trimIndent()

    @Test fun `search parses, drops library results and keeps the message`() {
        val r = Requests.visible(Requests.parseSearch(searchJson))
        assertEquals(listOf("a1", "a3"), r.artists.map { it.mbid })
        assertEquals(listOf("b1"), r.albums.map { it.mbid })
        assertFalse(r.lidarrOk)
        assertEquals("Lidarr's metadata server is down", r.message)
    }

    @Test fun `result lines and pills`() {
        val r = Requests.parseSearch(searchJson)
        assertEquals("indie band from Leeds · since 2014", Requests.artistLine(r.artists[0]))
        assertEquals("EP · Salt Lines · 2019", Requests.albumLine(r.albums[0]))
        assertEquals("Album · Owned Band", Requests.albumLine(r.albums[1]))
        assertNull(Requests.pill("none"))
        assertEquals("Requested", Requests.pill("requested"))
        assertEquals("In library", Requests.pill("library"))
    }

    @Test fun `artist page sections skip empty ones and keep the order`() {
        val page = Requests.parseArtist(
            """{"mbid":"a1","name":"Salt Lines","overview":"x","albums":[
               {"mbid":"1","title":"S","type":"Single","year":2024},
               {"mbid":"2","title":"A","type":"Album","year":2022},
               {"mbid":"3","title":"E","type":"EP","year":2020,"state":"requested"}]}""",
        )
        val s = Requests.sections(page.albums)
        assertEquals(listOf("Albums", "EPs", "Singles"), s.map { it.first })
        assertEquals("A", s[0].second.single().title)
        assertEquals(listOf("Albums"), Requests.sections(page.albums.filter { it.type == "Album" }).map { it.first })
        assertEquals(listOf("1", "2"), Requests.pickable(page.albums).map { it.mbid })
    }

    @Test fun `add sheet options, defaults and button`() {
        assertEquals(listOf("All albums", "Only new releases", "Pick albums"), Requests.monitorOptions(false).map { it.title })
        assertEquals(4, Requests.monitorOptions(true).size)
        assertEquals(ReqMonitor.ALL, Requests.monitorDefault(false))
        assertEquals(ReqMonitor.ALBUM, Requests.monitorDefault(true))
        assertEquals("Spare Parts only", Requests.monitorSubtitle(ReqMonitor.ALBUM, "Spare Parts"))
        assertEquals("Add", Requests.addButton(ReqMonitor.NEW))
        assertEquals("Add and search", Requests.addButton(ReqMonitor.ALL))
        assertFalse(Requests.canAdd(ReqMonitor.PICK, 0))
        assertTrue(Requests.canAdd(ReqMonitor.PICK, 1))
    }

    private val a = ReqAlbum(mbid = "b1", title = "Spare Parts", artist = "Salt Lines", artistMbid = "a1")

    @Test fun `artist body per monitor choice`() {
        val all = Requests.artistBody("a1", "Salt Lines", ReqMonitor.ALL, listOf(a))
        assertEquals("all", all["monitor"]!!.jsonPrimitive.content)
        assertEquals(0, all["albums"]!!.jsonArray.size) // no list for all albums
        assertFalse("options" in all)
        val new = Requests.artistBody("a1", "Salt Lines", ReqMonitor.NEW, emptyList())
        assertEquals("new", new["monitor"]!!.jsonPrimitive.content)
        val one = Requests.artistBody("a1", "Salt Lines", ReqMonitor.ALBUM, listOf(a))
        assertEquals("album", one["monitor"]!!.jsonPrimitive.content)
        assertEquals("b1", one["albums"]!!.jsonArray[0].jsonObject["mbid"]!!.jsonPrimitive.content)
        val pick = Requests.artistBody("a1", "Salt Lines", ReqMonitor.PICK, listOf(a, a.copy(mbid = "b2", title = "Two")))
        assertEquals(2, pick["albums"]!!.jsonArray.size)
    }

    @Test fun `options are sent only when changed`() {
        assertFalse("options" in Requests.artistBody("a1", "n", ReqMonitor.ALL, emptyList(), ReqChoice()))
        val b = Requests.artistBody("a1", "n", ReqMonitor.ALL, emptyList(), ReqChoice(rootFolderPath = "/music", qualityProfileId = 3))
        val o = b["options"]!!.jsonObject
        assertEquals("/music", o["rootFolderPath"]!!.jsonPrimitive.content)
        assertEquals("3", o["qualityProfileId"]!!.jsonPrimitive.content)
        assertFalse("metadataProfileId" in o)
    }

    @Test fun `album body takes the artist from the hit or the page`() {
        val b = Requests.albumBody(a, null, null)
        assertEquals("Salt Lines", b["artist"]!!.jsonPrimitive.content)
        assertEquals("a1", b["artistMbid"]!!.jsonPrimitive.content)
        val c = Requests.albumBody(ReqAlbum(mbid = "b9", title = "T"), "Page Artist", "a9")
        assertEquals("Page Artist", c["artist"]!!.jsonPrimitive.content)
        assertEquals("a9", c["artistMbid"]!!.jsonPrimitive.content)
        assertFalse("artistMbid" in Requests.albumBody(ReqAlbum(mbid = "b9", title = "T"), "X", null))
    }

    @Test fun `error toasts`() {
        assertEquals("Lidarr isn't set up on the server", Requests.sendError(RadioHttpException(503)))
        assertEquals("Lidarr couldn't take that request", Requests.sendError(RadioHttpException(502)))
        assertEquals("Couldn't send the request", Requests.sendError(RadioHttpException(422)))
        assertEquals("Couldn't send the request", Requests.sendError(java.io.IOException("x")))
        assertEquals("Requested: Salt Lines", Requests.requestedToast("Salt Lines"))
    }

    private fun item(id: String, status: String, at: Long = 0, kind: String = "album", readyAt: Long? = null, albumId: String? = null) =
        ReqItem(id = id, kind = kind, name = id, artist = "Artist", status = status, requestedAt = at, readyAt = readyAt, albumId = albumId)

    private val list = listOf(
        item("s", "searching", 5), item("d", "downloading", 9), item("i", "importing", 7), item("w", "watching", 1),
        item("r", "ready", 3, readyAt = 100, albumId = "al-1"), item("n", "notfound", 4), item("f", "failed", 8),
    )

    @Test fun `tab filtering and counts`() {
        assertEquals(listOf("d", "i", "s", "w"), Requests.filter(list, ReqTab.ACTIVE).map { it.id })
        assertEquals(listOf("r"), Requests.filter(list, ReqTab.READY).map { it.id })
        assertEquals(listOf("f", "n"), Requests.filter(list, ReqTab.PROBLEMS).map { it.id })
        assertEquals(4, Requests.activeCount(list))
        assertEquals(mapOf(ReqTab.ACTIVE to 4, ReqTab.READY to 1, ReqTab.PROBLEMS to 2), Requests.counts(list))
        assertTrue(Requests.shouldAutoRefresh(list))
        assertFalse(Requests.shouldAutoRefresh(list.filter { it.status == "ready" || it.status == "failed" }))
    }

    @Test fun `default tab prefers active`() {
        assertEquals(ReqTab.ACTIVE, Requests.defaultTab(list))
        assertEquals(ReqTab.READY, Requests.defaultTab(list.filter { it.status == "ready" }))
        assertEquals(ReqTab.PROBLEMS, Requests.defaultTab(list.filter { it.status == "failed" }))
        assertEquals(ReqTab.ACTIVE, Requests.defaultTab(emptyList()))
    }

    @Test fun `list parses and progress only shows while downloading`() {
        val l = Requests.parseList(
            """{"now": 1700, "lidarrOk": true, "message": null, "items": [
               {"id":"x1","kind":"album","mbid":"m","name":"Spare Parts","artist":"Salt Lines","status":"downloading","statusText":"Downloading 42%",
                "progress":42,"canRetry":false,"requestedAt":10,"readyAt":null,"coverUrl":null,"albumId":null,"albums":[],"albumCount":1,"readyCount":0},
               {"id":"x2","kind":"artist","name":"Salt Lines","status":"ready","statusText":"Ready","albumCount":2,"readyCount":1,
                "albums":[{"mbid":"m1","title":"One","status":"ready","navidromeId":"al-7","readyAt":50}]}]}""",
        )
        assertEquals(1700, l.now)
        assertEquals(0.42f, Requests.progressFraction(l.items[0])!!, 0.001f)
        assertNull(Requests.progressFraction(l.items[1]))
        assertEquals("al-7", l.items[1].openAlbumId)
        assertEquals("1 of 2 albums ready", Requests.rowSubtitle(l.items[1]))
        assertEquals("Salt Lines", Requests.rowSubtitle(l.items[0]))
        assertEquals(listOf("x2"), Requests.withoutItem(l.items, "x1").map { it.id })
    }

    @Test fun `first poll records the clock and alerts nothing`() {
        assertTrue(Requests.alerts(list, null).isEmpty())
        assertEquals(500L, Requests.nextLastAlert(null, 500))
    }

    @Test fun `alerts are the albums ready after lastAlertAt`() {
        val items = listOf(
            item("old", "ready", readyAt = 90, albumId = "al-1"),
            item("new", "ready", readyAt = 120, albumId = "al-2"),
            item("same", "ready", readyAt = 100, albumId = "al-3"),
            item("noid", "ready", readyAt = 130, albumId = null),
            item("busy", "downloading", readyAt = 140, albumId = "al-4"),
            ReqItem(
                id = "art", kind = "artist", name = "Band", artist = "Band", status = "ready",
                albums = listOf(
                    ReqAlbumStatus("m1", "First", "ready", navidromeId = "al-5", readyAt = 110),
                    ReqAlbumStatus("m2", "Second", "ready", navidromeId = "al-6", readyAt = 95),
                    ReqAlbumStatus("m3", "Third", "downloading", navidromeId = null, readyAt = null),
                ),
            ),
        )
        val got = Requests.alerts(items, 100)
        assertEquals(listOf("First", "new"), got.map { it.albumTitle })
        assertEquals(listOf("al-5", "al-2"), got.map { it.navidromeId })
        assertEquals("Ready: First", Requests.alertTitle(got[0]))
        assertEquals("Band is in your library.", Requests.alertText(got[0]))
        assertEquals(600L, Requests.nextLastAlert(500, 600))
        assertEquals(500L, Requests.nextLastAlert(500, 400)) // a clock step back never re-alerts
    }

    // ---- search flow ----

    private fun hit(name: String) = ReqSearchResponse(artists = listOf(ReqArtist(mbid = "m-$name", name = name)))

    @Test fun `short queries never reach the server and the section hides`() = runTest {
        val q = MutableStateFlow("")
        val searched = mutableListOf<String>()
        val seen = mutableListOf<ReqSearchUi>()
        val job = launch { Requests.searchFlow(q) { searched += it; hit(it) }.collect { seen += it } }
        runCurrent()
        q.value = "a"; advanceTimeBy(500); runCurrent()
        assertTrue(searched.isEmpty())
        assertEquals(ReqSearchUi.Hidden, seen.last())
        job.cancel()
    }

    @Test fun `typing is debounced 400 ms`() = runTest {
        val q = MutableStateFlow("")
        val searched = mutableListOf<String>()
        val job = launch { Requests.searchFlow(q) { searched += it; hit(it) }.collect { } }
        runCurrent()
        q.value = "sa"; advanceTimeBy(300)
        q.value = "sal"; advanceTimeBy(300); runCurrent()
        assertTrue(searched.isEmpty())
        advanceTimeBy(150); runCurrent()
        assertEquals(listOf("sal"), searched)
        job.cancel()
    }

    @Test fun `a slow answer for an older query is dropped`() = runTest {
        val q = MutableStateFlow("")
        val seen = mutableListOf<ReqSearchUi>()
        val job = launch {
            Requests.searchFlow(q) { s -> if (s == "slow") delay(5000); hit(s) }.collect { seen += it }
        }
        runCurrent()
        q.value = "slow"; advanceTimeBy(450)
        q.value = "fast"; advanceTimeBy(450); runCurrent()
        advanceTimeBy(6000); runCurrent()
        val results = seen.filterIsInstance<ReqSearchUi.Results>()
        assertEquals(1, results.size)
        assertEquals("fast", results.single().artists.single().name)
        job.cancel()
    }

    @Test fun `503 hides the section, other failures show the message, empty hides`() = runTest {
        suspend fun last(block: suspend (String) -> ReqSearchResponse): ReqSearchUi {
            val q = MutableStateFlow("")
            var last: ReqSearchUi = ReqSearchUi.Searching
            val job = launch { Requests.searchFlow(q, search = block).collect { last = it } }
            runCurrent()
            q.value = "salt"; advanceTimeBy(500); runCurrent()
            job.cancel()
            return last
        }
        assertEquals(ReqSearchUi.Hidden, last { throw RadioHttpException(503) })
        assertEquals(ReqSearchUi.Failed(Requests.SEARCH_ERROR), last { throw RadioHttpException(502) })
        assertEquals(ReqSearchUi.Failed(Requests.SEARCH_ERROR), last { throw java.io.IOException("down") })
        assertEquals(ReqSearchUi.Hidden, last { ReqSearchResponse() })
        // only library hits: nothing left, so the section is absent
        assertEquals(ReqSearchUi.Hidden, last { ReqSearchResponse(artists = listOf(ReqArtist(name = "x", state = "library"))) })
    }
}

class RequestAlertPollTest {
    private fun ready(name: String, at: Long, id: String) = ReqItem(id = name, name = name, artist = "Band", status = "ready", readyAt = at, albumId = id)

    @Test fun `the first poll records now and posts nothing, the next posts only what is new`() = kotlinx.coroutines.runBlocking {
        var stored: Long? = null
        val posted = mutableListOf<String>()
        val list = ReqList(now = 200, items = listOf(ready("Old", 150, "al-1")))
        val first = pollRequestAlerts({ list }, { stored }, { stored = it }, { posted += it.albumTitle })
        assertTrue(first.posted.isEmpty())
        assertEquals(200L, stored)
        val second = pollRequestAlerts({ ReqList(now = 300, items = list.items + ready("New", 250, "al-2")) }, { stored }, { stored = it }, { posted += it.albumTitle })
        assertEquals(listOf("New"), posted)
        assertEquals(300L, second.recordedAt)
        // the same list again: nothing twice
        pollRequestAlerts({ ReqList(now = 400, items = list.items + ready("New", 250, "al-2")) }, { stored }, { stored = it }, { posted += it.albumTitle })
        assertEquals(listOf("New"), posted)
    }

    @Test fun `a failed fetch stores nothing so the next poll still sees the album`() = kotlinx.coroutines.runBlocking {
        var stored: Long? = 100
        try {
            pollRequestAlerts({ throw RadioHttpException(502) }, { stored }, { stored = it }, { })
            org.junit.Assert.fail()
        } catch (_: RadioHttpException) {}
        assertEquals(100L, stored)
    }
}
