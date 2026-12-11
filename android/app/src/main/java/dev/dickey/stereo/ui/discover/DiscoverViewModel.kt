package dev.dickey.stereo.ui.discover

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.dickey.stereo.radio.Discover
import dev.dickey.stereo.radio.DiscoverItem
import dev.dickey.stereo.radio.DiscoverShelf
import dev.dickey.stereo.radio.HiddenItem
import dev.dickey.stereo.radio.RadioApi
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** State of the Discover page. Shelves already shown are kept when a refresh fails. */
class DiscoverViewModel : ViewModel() {
    var shelves by mutableStateOf<List<DiscoverShelf>?>(null)
    var canRequest by mutableStateOf(false)
    var hiddenCount by mutableStateOf(0)

    /** The Hidden suggestions list (null until opened). */
    var hidden by mutableStateOf<List<HiddenItem>?>(null)
    var loading by mutableStateOf(false)
    var error by mutableStateOf(false)

    /** True while a re-roll (Refresh button or pull down) is running, so the page says it is finding something different. */
    var rerolling by mutableStateOf(false)

    /** Item keys with a request in flight. */
    var requesting by mutableStateOf<Set<String>>(emptySet())

    /** One-shot message for the screen to toast. */
    var toast by mutableStateOf<String?>(null)
    private var job: Job? = null

    fun load(api: RadioApi, refresh: Boolean = false) {
        if (loading) return
        loading = true
        rerolling = refresh
        error = false
        job = viewModelScope.launch {
            try {
                val r = api.discover(refresh)
                shelves = r.shelves
                canRequest = r.canRequest
                hiddenCount = r.hiddenCount
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = true
                toast = Discover.LOAD_ERROR
            } finally {
                loading = false
                rerolling = false
            }
        }
    }

    /** Not interested: tell the server, then take the item (and, for an artist, their albums) off the page. */
    fun hide(api: RadioApi, item: DiscoverItem) {
        viewModelScope.launch {
            try {
                api.hideDiscover(item)
                shelves = shelves?.let { Discover.remove(it, item) }
                hiddenCount += 1
                hidden = null
                toast = "Hidden: ${item.name}. Undo under Hidden suggestions."
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                toast = Discover.HIDE_FAILED
            }
        }
    }

    fun loadHidden(api: RadioApi) {
        viewModelScope.launch {
            try {
                hidden = api.hiddenDiscover()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                toast = Discover.LOAD_ERROR
            }
        }
    }

    /** Show again: the item comes back at the next refresh. */
    fun unhide(api: RadioApi, h: HiddenItem) {
        viewModelScope.launch {
            try {
                api.unhideDiscover(h)
                hidden = hidden?.filterNot { it.key == h.key }
                hiddenCount = (hiddenCount - 1).coerceAtLeast(0)
                toast = "${h.name} will show up again"
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                toast = Discover.HIDE_FAILED
            }
        }
    }

    fun request(api: RadioApi, item: DiscoverItem) {
        val key = item.key
        if (key in requesting) return
        requesting = requesting + key
        viewModelScope.launch {
            try {
                api.requestDiscover(item)
                shelves = shelves?.let { Discover.markRequested(it, key) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                toast = Discover.requestError(e)
            } finally {
                requesting = requesting - key
            }
        }
    }
}
