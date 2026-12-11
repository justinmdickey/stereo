package dev.dickey.stereo.data

import dev.dickey.stereo.api.Playlist
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Playlists the user just deleted. Every place that lists playlists (the Playlists tab, the "add to playlist" picker)
 * drops these ids at once, so a delete shows everywhere without waiting for a reload. A failed delete un-hides the id.
 */
class HiddenPlaylists {
    private val _ids = MutableStateFlow<Set<String>>(emptySet())
    val ids: StateFlow<Set<String>> = _ids.asStateFlow()

    fun hide(id: String) { _ids.value = _ids.value + id }
    fun unhide(id: String) { _ids.value = _ids.value - id }
}

fun List<Playlist>.without(hidden: Set<String>): List<Playlist> = if (hidden.isEmpty()) this else filter { it.id !in hidden }
