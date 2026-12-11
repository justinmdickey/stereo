package dev.dickey.stereo.ui.aiplaylist

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.dickey.stereo.radio.AiEndpoint
import dev.dickey.stereo.radio.DraftLength
import dev.dickey.stereo.radio.DraftOps
import dev.dickey.stereo.radio.DraftSong
import dev.dickey.stereo.radio.RadioApi
import dev.dickey.stereo.radio.RadioHttpException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** The length choices on the prompt screen. */
enum class LengthChoice(val label: String, val length: DraftLength) {
    SONGS_25("25 songs", DraftLength.Songs(25)),
    SONGS_50("50 songs", DraftLength.Songs(50)),
    HOUR_1("1 h", DraftLength.Minutes(60)),
    HOUR_2("2 h", DraftLength.Minutes(120)),
}

/** Plain text for a failed draft request. Never includes request content (the custom API key travels in it). */
fun describeDraftError(e: Throwable): String = when {
    e is RadioHttpException && e.code == 502 -> "The radio server couldn't build a playlist from that. Try different words."
    e is RadioHttpException && e.code == 401 -> "The radio server didn't accept your sign-in."
    e is RadioHttpException -> "The radio server answered with an error (HTTP ${e.code})."
    e is java.io.IOException -> "Could not reach the radio station"
    else -> "Something went wrong (${e.javaClass.simpleName})"
}

/**
 * State of the prompt and draft screens. The draft lives only here (memory); nothing reaches Navidrome until
 * [save] is called by the screen.
 */
class AiPlaylistViewModel : ViewModel() {
    var prompt by mutableStateOf("")
    var length by mutableStateOf(LengthChoice.SONGS_25)
    var fromPlaying by mutableStateOf(false)
    var loading by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)

    /** Non-null once a draft exists; the screen then shows the draft instead of the prompt. */
    var songs by mutableStateOf<List<DraftSong>?>(null)
    var name by mutableStateOf("")
    var warning by mutableStateOf<String?>(null)
    var saving by mutableStateOf(false)

    /** The user changed the draft by hand since it was generated (Regenerate asks before throwing that away). */
    var edited by mutableStateOf(false)
    private var job: Job? = null

    fun generate(api: RadioApi, endpoint: suspend () -> AiEndpoint?, seedSongId: String?, regenerate: Boolean = false) {
        if (loading) return
        val exclude = if (regenerate) songs.orEmpty().map { it.id } else emptyList()
        loading = true
        error = null
        job = viewModelScope.launch {
            try {
                val res = api.draftPlaylist(prompt, length.length, if (fromPlaying) seedSongId else null, exclude, endpoint())
                if (res.songs.isEmpty()) {
                    error = "The radio server found no songs for that. Try different words."
                } else {
                    songs = res.songs
                    if (!regenerate || name.isBlank()) name = res.title
                    warning = res.warning
                    edited = false
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = describeDraftError(e)
            } finally {
                loading = false
            }
        }
    }

    fun cancel() { job?.cancel(); loading = false }

    fun remove(index: Int) { songs = songs?.let { DraftOps.remove(it, index) }; edited = true }
    fun move(index: Int, delta: Int) { songs = songs?.let { DraftOps.move(it, index, delta) }; edited = true }

    /** Back from the draft to the prompt (the prompt is kept). */
    fun discardDraft() { songs = null; warning = null; edited = false; error = null }
}
