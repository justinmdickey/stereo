package dev.dickey.stereo.data

import dev.dickey.stereo.api.Playlist
import org.junit.Assert.assertEquals
import org.junit.Test

class HiddenPlaylistsTest {
    private val all = listOf(Playlist(id = "a", name = "A"), Playlist(id = "b", name = "B"), Playlist(id = "c", name = "C"))

    @Test
    fun `a hidden playlist drops out of the list and comes back when the delete fails`() {
        val hidden = HiddenPlaylists()
        assertEquals(listOf("a", "b", "c"), all.without(hidden.ids.value).map { it.id })
        hidden.hide("b")
        assertEquals(listOf("a", "c"), all.without(hidden.ids.value).map { it.id })
        hidden.unhide("b")
        assertEquals(listOf("a", "b", "c"), all.without(hidden.ids.value).map { it.id })
    }
}
