package dev.dickey.stereo.ui.requests

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.dickey.stereo.radio.RadioApi
import dev.dickey.stereo.radio.ReqAlbum
import dev.dickey.stereo.radio.ReqArtistPage
import dev.dickey.stereo.radio.ReqChoice
import dev.dickey.stereo.radio.ReqMonitor
import dev.dickey.stereo.radio.ReqOptions
import dev.dickey.stereo.radio.Requests
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** State of the artist preview (a MusicBrainz artist not yet in the library) and its add sheet. */
class RequestArtistViewModel : ViewModel() {
    var page by mutableStateOf<ReqArtistPage?>(null)
    var loading by mutableStateOf(false)
    var error by mutableStateOf(false)
    var options by mutableStateOf<ReqOptions?>(null)

    /** The add sheet: null = closed; [sheetAlbum] is the album it was opened from (Just this album). */
    var sheetOpen by mutableStateOf(false)
    var sheetAlbum by mutableStateOf<ReqAlbum?>(null)
    var adding by mutableStateOf(false)
    var toast by mutableStateOf<String?>(null)

    /** Albums requested here (mbid) and whether the whole artist was; flips pills at once. */
    var requestedAlbums by mutableStateOf<Set<String>>(emptySet())
    var artistRequested by mutableStateOf(false)

    fun load(api: RadioApi, mbid: String) {
        if (loading) return
        loading = true; error = false
        viewModelScope.launch {
            try {
                page = api.requestArtist(mbid)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = true
            } finally {
                loading = false
            }
        }
    }

    fun openSheet(api: RadioApi, album: ReqAlbum?) {
        sheetAlbum = album
        sheetOpen = true
        if (options == null) viewModelScope.launch {
            try { options = api.requestOptions() } catch (e: CancellationException) { throw e } catch (_: Exception) { /* sheet works with Lidarr's defaults */ }
        }
    }

    fun closeSheet() { sheetOpen = false; sheetAlbum = null }

    /** [onDone] gets the MBIDs to mark requested (shared with Search). */
    fun add(api: RadioApi, monitor: ReqMonitor, picked: List<ReqAlbum>, choice: ReqChoice, onDone: (Set<String>) -> Unit) {
        val p = page ?: return
        if (adding) return
        adding = true
        viewModelScope.launch {
            try {
                val from = sheetAlbum
                val marked: Set<String>
                if (monitor == ReqMonitor.ALBUM && from != null) {
                    api.requestAlbumAdd(Requests.albumBody(from, p.name, p.mbid, choice))
                    marked = setOf(from.mbid)
                } else {
                    api.requestArtistAdd(Requests.artistBody(p.mbid, p.name, monitor, picked, choice))
                    marked = if (monitor == ReqMonitor.PICK) picked.map { it.mbid }.toSet() else setOf(p.mbid)
                }
                requestedAlbums = requestedAlbums + marked
                if (monitor == ReqMonitor.ALL || monitor == ReqMonitor.NEW) artistRequested = true
                toast = Requests.requestedToast(if (monitor == ReqMonitor.ALBUM && from != null) from.title else p.name)
                closeSheet()
                onDone(marked)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                toast = Requests.sendError(e)
            } finally {
                adding = false
            }
        }
    }
}
