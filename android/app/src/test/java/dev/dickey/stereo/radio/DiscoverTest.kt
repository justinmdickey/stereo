package dev.dickey.stereo.radio

import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DiscoverTest {
    private val page = """
        {"canRequest": true, "extra": 1,
         "shelves": [
          {"id": "because-1", "title": "Because you play Velvet Lanterns", "kind": "artist",
           "items": [{"kind": "artist", "name": "Copper Tide", "artist": "Copper Tide", "mbid": "m1", "year": null,
                      "reason": "Fans of Velvet Lanterns also play them", "coverUrl": null,
                      "listenUrl": "https://listenbrainz.org/artist/m1/", "requested": false}]},
          {"id": "new", "title": "New releases", "kind": "album",
           "items": [{"kind": "album", "name": "Spare Parts", "artist": "Quiet Engines", "mbid": "m2", "year": 2019,
                      "reason": null, "coverUrl": "http://x/c.png", "listenUrl": null, "requested": true}]},
          {"id": "empty", "title": "Nothing", "kind": "artist", "items": []}
         ]}
    """.trimIndent()

    @Test fun `parses a page with nulls and drops empty shelves`() {
        val r = Discover.parse(page)
        assertTrue(r.canRequest)
        assertEquals(listOf("because-1", "new"), r.shelves.map { it.id })
        val artist = r.shelves[0].items[0]
        assertNull(artist.year); assertNull(artist.coverUrl)
        assertEquals("https://listenbrainz.org/artist/m1/", artist.listenUrl)
        val album = r.shelves[1].items[0]
        assertEquals(2019, album.year); assertNull(album.listenUrl); assertNull(album.reason)
    }

    @Test fun `empty shelves list is fine`() {
        val r = Discover.parse("""{"canRequest": false, "shelves": []}""")
        assertFalse(r.canRequest)
        assertTrue(r.shelves.isEmpty())
    }

    @Test fun `album subtitle is artist and year, artist has none`() {
        val r = Discover.parse(page)
        assertNull(r.shelves[0].items[0].subtitle)
        assertEquals("Quiet Engines · 2019", r.shelves[1].items[0].subtitle)
        assertEquals("Quiet Engines", DiscoverItem(kind = "album", name = "A", artist = "Quiet Engines").subtitle)
    }

    @Test fun `request is hidden without canRequest, for songs and without an mbid`() {
        val artist = DiscoverItem(kind = "artist", name = "A", mbid = "m")
        assertTrue(Discover.showRequest(artist, true))
        assertFalse(Discover.showRequest(artist, false))
        assertFalse(Discover.showRequest(artist.copy(kind = "song"), true))
        assertFalse(Discover.showRequest(artist.copy(mbid = null), true))
    }

    @Test fun `requested true starts as requested`() {
        assertEquals(RequestState.REQUESTED, Discover.initialState(DiscoverItem(name = "A", requested = true)))
        assertEquals(RequestState.IDLE, Discover.initialState(DiscoverItem(name = "A")))
    }

    @Test fun `request body has kind, mbid and name`() {
        val b = Discover.requestBody(DiscoverItem(kind = "album", name = "Spare Parts", mbid = "m2"))
        assertEquals("album", b["kind"]!!.jsonPrimitive.content)
        assertEquals("m2", b["mbid"]!!.jsonPrimitive.content)
        assertEquals("Spare Parts", b["name"]!!.jsonPrimitive.content)
    }

    @Test fun `markRequested flips every copy of the item and nothing else`() {
        val a = DiscoverItem(kind = "artist", name = "A", mbid = "m1")
        val b = DiscoverItem(kind = "album", name = "B", mbid = "m1") // same mbid, different kind
        val shelves = listOf(DiscoverShelf("s1", "One", "artist", listOf(a, b)), DiscoverShelf("s2", "Two", "artist", listOf(a)))
        val out = Discover.markRequested(shelves, a.key)
        assertTrue(out[0].items[0].requested)
        assertFalse(out[0].items[1].requested)
        assertTrue(out[1].items[0].requested)
        assertFalse(shelves[0].items[0].requested)
    }

    @Test fun `request errors map to the spec's texts`() {
        assertEquals("Lidarr isn't set up on the server", Discover.requestError(RadioHttpException(503)))
        assertEquals("Lidarr couldn't take that request", Discover.requestError(RadioHttpException(502)))
        assertEquals("Couldn't send the request", Discover.requestError(RadioHttpException(401)))
        assertEquals("Couldn't send the request", Discover.requestError(java.io.IOException("boom")))
    }

    @Test fun `shelf subtitle says the reason once`() {
        fun shelf(vararg reasons: String?) = DiscoverShelf(items = reasons.map { DiscoverItem(reason = it) })
        assertEquals("Fans of A also play them", shelf("Fans of A also play them", "Fans of A also play them").subtitle)
        assertEquals("Not in your library yet", shelf("Not in your library yet, by A", "Not in your library yet, by B").subtitle)
        assertEquals("New from artists you play", shelf("New from A", "New from B").subtitle)
        assertNull(shelf("7 plays on X", "3 plays on X").subtitle)
        assertNull(shelf(null, "").subtitle)
    }

    private val v2 = """
        {"canRequest": true, "hiddenCount": 2, "shelves": [
          {"id": "artists", "title": "Artists you might like", "kind": "artist", "items": [
            {"kind": "artist", "name": "Copper Tide", "mbid": "m1", "reason": "Because you like Velvet Lanterns", "imageUrl": "https://commons.example/c.jpg"},
            {"kind": "artist", "name": "Low Meridian", "mbid": "m2", "reason": "Because you like Quiet Engines and Harbor Choir"}]},
          {"id": "missing", "title": "More", "kind": "album", "items": [
            {"kind": "album", "name": "Spare Parts", "artist": "Quiet Engines", "mbid": "m3", "year": 2019, "reason": "Not in your library yet, by Quiet Engines"}]}]}
    """.trimIndent()

    @Test fun `new fields parse and an old page has defaults`() {
        val r = Discover.parse(v2)
        assertEquals(2, r.hiddenCount)
        assertEquals("https://commons.example/c.jpg", r.shelves[0].items[0].imageUrl)
        assertNull(r.shelves[0].items[1].imageUrl)
        assertEquals(0, Discover.parse(page).hiddenCount)
        assertNull(Discover.parse(page).shelves[0].items[0].imageUrl)
    }

    @Test fun `an artist shows its because line small under the name and the shelf says nothing`() {
        val r = Discover.parse(v2)
        assertEquals("Because you like Velvet Lanterns", r.shelves[0].items[0].because)
        assertEquals("Because you like Quiet Engines and Harbor Choir", r.shelves[0].items[1].because)
        assertNull(r.shelves[0].subtitle)
        assertNull(r.shelves[1].items[0].because)
        assertEquals("Not in your library yet", r.shelves[1].subtitle)
        assertNull(DiscoverItem(kind = "artist", name = "A", reason = "Fans of X also play them").because)
    }

    @Test fun `hide body carries the artist only for albums and the mbid when there is one`() {
        val a = Discover.hideBody(DiscoverItem(kind = "artist", name = "Copper Tide", artist = "Copper Tide", mbid = "m1"))
        assertEquals(setOf("kind", "name", "mbid"), a.keys)
        val al = Discover.hideBody(DiscoverItem(kind = "album", name = "Spare Parts", artist = "Quiet Engines"))
        assertEquals(setOf("kind", "name", "artist"), al.keys)
        assertEquals("Quiet Engines", al["artist"]!!.jsonPrimitive.content)
    }

    @Test fun `hiding an artist takes their albums and empty shelves off the page`() {
        val shelves = Discover.parse(v2).shelves
        val after = Discover.remove(shelves, shelves[0].items[0])
        assertEquals(listOf("Low Meridian"), after[0].items.map { it.name })
        val gone = Discover.remove(after, shelves[1].items[0])
        assertEquals(listOf("artists"), gone.map { it.id })
        val byArtist = Discover.remove(shelves, DiscoverItem(kind = "artist", name = "quiet engines", mbid = "zz"))
        assertEquals(listOf("artists"), byArtist.map { it.id })
    }

    @Test fun `hidden list parses with missing fields`() {
        val h = Discover.parseHidden("""{"items": [{"kind": "album", "name": "Spare Parts", "artist": "Quiet Engines", "mbid": null, "hiddenAt": 5}, {"name": "Low Meridian"}]}""")
        assertEquals("Album by Quiet Engines", h[0].line)
        assertEquals("Artist", h[1].line)
        assertEquals("artist:Low Meridian", h[1].key)
        assertTrue(Discover.parseHidden("{}").isEmpty())
    }
}
