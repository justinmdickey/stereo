package dev.dickey.stereo.radio

import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import dev.dickey.stereo.data.FakeCipher
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class AiPlaylistTest {
    @get:Rule val tmp = TemporaryFolder()
    private val sub: JsonObject = buildJsonObject { put("u", JsonPrimitive("u")); put("t", JsonPrimitive("t")); put("s", JsonPrimitive("s")) }
    private fun songs(n: Int) = (1..n).map { DraftSong("s$it", "T$it", "A$it", durationSec = 200) }

    @Test fun `request body has the contract's field names`() {
        val b = buildDraftBody(" road trip ", DraftLength.Minutes(90), "s1", listOf("s9", "s8"), AiEndpoint("https://llm.example/v1", "m", "sk-secret"), sub)
        assertEquals("road trip", b["prompt"]!!.jsonPrimitive.content)
        assertEquals(90, b["length"]!!.jsonObject["minutes"]!!.jsonPrimitive.content.toInt())
        assertNull(b["length"]!!.jsonObject["songs"])
        assertEquals("s1", b["seed"]!!.jsonObject["song_id"]!!.jsonPrimitive.content)
        assertEquals(listOf("s9", "s8"), b["exclude_ids"]!!.jsonArray.map { it.jsonPrimitive.content })
        val llm = b["llm"]!!.jsonObject
        assertEquals("https://llm.example/v1", llm["base_url"]!!.jsonPrimitive.content)
        assertEquals("m", llm["model"]!!.jsonPrimitive.content)
        assertEquals("sk-secret", llm["api_key"]!!.jsonPrimitive.content)
        assertEquals("u", b["subsonic"]!!.jsonObject["u"]!!.jsonPrimitive.content)
    }

    @Test fun `default endpoint sends no llm block and songs length`() {
        val b = buildDraftBody("x", DraftLength.Songs(25), null, emptyList(), null, sub)
        assertNull(b["llm"]); assertNull(b["seed"]); assertNull(b["exclude_ids"])
        assertEquals(25, b["length"]!!.jsonObject["songs"]!!.jsonPrimitive.content.toInt())
    }

    @Test fun `seed only request needs no prompt`() {
        assertNull(buildDraftBody("  ", DraftLength.Songs(10), "s1", emptyList(), null, sub)["prompt"])
    }

    @Test fun `response parses and tolerates extra fields`() {
        val r = Json { ignoreUnknownKeys = true }.decodeFromString(
            DraftResponse.serializer(),
            """{"title":"Road","source":"fallback","warning":"Model unavailable","totalSec":400,"extra":1,
               "songs":[{"id":"a","title":"T","artist":"A","album":"Al","coverArt":"al-1","durationSec":201,"reason":"bright"}]}""",
        )
        assertEquals("fallback", r.source); assertEquals("Model unavailable", r.warning)
        assertEquals(DraftSong("a", "T", "A", "Al", "al-1", 201, "bright"), r.songs.single())
    }

    @Test fun `endpoint toString never shows the key`() {
        val e = AiEndpoint("https://x/v1", "m", "sk-very-secret")
        assertFalse(e.toString().contains("sk-very-secret"))
        assertFalse(e.copy().toString().contains("secret"))
    }

    @Test fun `remove and move`() {
        val l = songs(4)
        assertEquals(listOf("s1", "s3", "s4"), DraftOps.remove(l, 1).map { it.id })
        assertEquals(l, DraftOps.remove(l, 9))
        assertEquals(listOf("s2", "s1", "s3", "s4"), DraftOps.move(l, 0, 1).map { it.id })
        assertEquals(listOf("s1", "s2", "s4", "s3"), DraftOps.move(l, 3, -1).map { it.id })
        assertEquals(l, DraftOps.move(l, 0, -1)); assertEquals(l, DraftOps.move(l, 3, 1))
    }

    @Test fun `summary line`() {
        assertEquals("24 songs, 1 h 20 min", DraftOps.summary(songs(24)))
        assertEquals("1 song, 3 min", DraftOps.summary(songs(1)))
        assertEquals("2 songs", DraftOps.summary(listOf(DraftSong("a"), DraftSong("b"))))
    }

    @Test fun `prefs seal the key and only send a complete custom endpoint`() = runTest {
        val file = File(tmp.root, "ai.preferences_pb")
        val ds = PreferenceDataStoreFactory.create { file }
        val prefs = AiPlaylistPrefs(ds, FakeCipher())
        assertNull(prefs.activeEndpoint())
        prefs.save(true, AiEndpoint(" https://llm.example/v1 ", "m", "sk-123"))
        assertEquals(AiEndpoint("https://llm.example/v1", "m", "sk-123"), prefs.activeEndpoint())
        // on disk the key is ciphertext, never the plain text
        val raw = ds.data.first().asMap().values.map { it.toString() }
        assertTrue(raw.any { it == "sealed:sk-123" }); assertFalse(raw.any { it == "sk-123" })
        prefs.save(false, AiEndpoint("https://llm.example/v1", "m", "sk-123"))
        assertNull(prefs.activeEndpoint())
        assertEquals("sk-123", prefs.settings().endpoint.apiKey) // kept while Default is chosen
        prefs.save(true, AiEndpoint("https://llm.example/v1", "", "sk-123"))
        assertNull(prefs.activeEndpoint()) // incomplete
        assertNotNull(prefs.settings())
    }
}
