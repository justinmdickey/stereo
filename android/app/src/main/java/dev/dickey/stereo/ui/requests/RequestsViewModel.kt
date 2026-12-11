package dev.dickey.stereo.ui.requests

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.dickey.stereo.radio.RadioApi
import dev.dickey.stereo.radio.ReqItem
import dev.dickey.stereo.radio.ReqTab
import dev.dickey.stereo.radio.Requests
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** State of the Requests screen. The list shown is kept when a refresh fails. */
class RequestsViewModel : ViewModel() {
    var items by mutableStateOf<List<ReqItem>?>(null)
    var message by mutableStateOf<String?>(null)
    var loading by mutableStateOf(false)
    var refreshing by mutableStateOf(false)
    var error by mutableStateOf(false)

    /** True after a 503: Lidarr isn't set up, so nothing of Requests is shown. */
    var unavailable by mutableStateOf(false)
    var tab by mutableStateOf<ReqTab?>(null)
    var busy by mutableStateOf<Set<String>>(emptySet())
    var toast by mutableStateOf<String?>(null)

    /** [silent]: the 10 s auto refresh; no spinner and no error toast. */
    fun load(api: RadioApi, refresh: Boolean = false, silent: Boolean = false) {
        if (loading) return
        loading = true
        if (!silent) refreshing = true
        viewModelScope.launch {
            try {
                val r = api.requests(refresh)
                items = r.items
                message = r.message?.takeIf { it.isNotBlank() }
                error = false
                unavailable = false
                if (tab == null) tab = Requests.defaultTab(r.items)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (Requests.notConfigured(e)) unavailable = true
                else if (!silent) { error = true; toast = Requests.LOAD_ERROR }
            } finally {
                loading = false
                refreshing = false
            }
        }
    }

    fun retry(api: RadioApi, item: ReqItem) {
        if (item.id in busy) return
        busy = busy + item.id
        viewModelScope.launch {
            try {
                api.requestRetry(item.id)
                items = items?.map { if (it.id == item.id) it.copy(status = "searching", statusText = "Searching", canRetry = false, progress = null) else it }
                loading = false
                load(api, refresh = true, silent = true)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                toast = Requests.sendError(e)
            } finally {
                busy = busy - item.id
            }
        }
    }

    /** Remove from list: the row goes at once; Lidarr is untouched. It comes back when the server refuses. */
    fun dismiss(api: RadioApi, item: ReqItem) {
        val before = items
        items = items?.let { Requests.withoutItem(it, item.id) }
        viewModelScope.launch {
            try {
                api.requestDismiss(item.id)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                items = before
                toast = "Couldn't remove that"
            }
        }
    }
}
