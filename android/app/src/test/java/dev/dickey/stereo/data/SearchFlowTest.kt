package dev.dickey.stereo.data

import dev.dickey.stereo.api.Artist
import dev.dickey.stereo.api.SearchResult
import dev.dickey.stereo.api.SubsonicException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class SearchFlowTest {
    private fun result(name: String) = SearchResult(artist = listOf(Artist(id = name, name = name)))

    @Test fun `typing is debounced and only the last query is searched`() = runTest {
        val q = MutableStateFlow("")
        val searched = mutableListOf<String>()
        val seen = mutableListOf<SearchUi>()
        val job = launch { searchFlow(q) { searched += it; result(it) }.collect { seen += it } }
        runCurrent()
        q.value = "b"; advanceTimeBy(100)
        q.value = "be"; advanceTimeBy(100)
        q.value = "bec"; advanceTimeBy(400); runCurrent()
        assertEquals(listOf("bec"), searched)
        assertTrue(seen.last() is SearchUi.Results)
        job.cancel()
    }

    @Test fun `a blank query goes back to idle without searching`() = runTest {
        val q = MutableStateFlow("beck")
        val searched = mutableListOf<String>()
        val seen = mutableListOf<SearchUi>()
        val job = launch { searchFlow(q) { searched += it; result(it) }.collect { seen += it } }
        advanceTimeBy(400); runCurrent()
        q.value = "   "; advanceTimeBy(400); runCurrent()
        assertEquals(listOf("beck"), searched)
        assertEquals(SearchUi.Idle, seen.last())
        job.cancel()
    }

    @Test fun `a slow older search is dropped when a newer query arrives`() = runTest {
        val q = MutableStateFlow("a")
        val seen = mutableListOf<SearchUi>()
        val job = launch {
            searchFlow(q) { if (it == "a") { delay(5_000); result("old") } else result("new") }.collect { seen += it }
        }
        advanceTimeBy(400); runCurrent()
        q.value = "b"; advanceTimeBy(400); runCurrent(); advanceTimeBy(6_000)
        val results = seen.filterIsInstance<SearchUi.Results>()
        assertEquals(1, results.size)
        assertEquals("new", results.single().result.artist.single().name)
        job.cancel()
    }

    @Test fun `a server error becomes a readable failure`() = runTest {
        val q = MutableStateFlow("x")
        val seen = mutableListOf<SearchUi>()
        val job = launch { searchFlow(q) { throw SubsonicException(40, "bad creds") }.collect { seen += it } }
        advanceTimeBy(400); runCurrent()
        assertEquals(SearchUi.Failed("Wrong username or password"), seen.last())
        job.cancel()
    }
}
