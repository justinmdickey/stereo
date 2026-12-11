package dev.dickey.stereo.radio

import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.data.QueueEntry
import dev.dickey.stereo.playback.PlaySource
import dev.dickey.stereo.playback.PlaybackController
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import java.io.IOException

/** One line in the on-air chat: the listener's call-in, or the station's reply. */
data class ChatLine(val fromListener: Boolean, val text: String)

/** What the radio screen shows. */
data class RadioUiState(
    val active: Boolean = false,
    val loading: Boolean = false,
    val error: String? = null,
    val vibe: String? = null,
    val rules: JsonObject? = null,
    /** song id -> why the station picked it. */
    val reasons: Map<String, String> = emptyMap(),
    /** "dj:<id>" -> the DJ's line for that segment. */
    val djTexts: Map<String, String> = emptyMap(),
    val chat: List<ChatLine> = emptyList(),
    /** Title of a seeded station ("The Killers Radio"); null for the Stereo FM vibe station. */
    val title: String? = null,
)

/** How [RadioSession.startSeeded] ended; the queue that was playing is untouched unless [Started]. */
sealed interface SeedOutcome {
    data object Started : SeedOutcome
    data object NothingToBuild : SeedOutcome
    data class Failed(val message: String) : SeedOutcome
}

/** The text after "Couldn't start radio: " for a failure that is not a 404. */
fun seedErrorMessage(e: Exception): String = when (e) {
    is java.net.UnknownHostException, is java.net.ConnectException, is java.net.SocketTimeoutException ->
        "Could not reach the radio station"
    else -> e.message ?: "unknown error"
}

/**
 * Runs the Stereo FM session: starts a station, keeps the queue fed, reports feedback, and lets the listener
 * call in. Owns no player state beyond "active" - the queue lives in the [PlaybackController].
 */
class RadioSession(
    private val api: RadioApi,
    private val prefs: RadioPrefs,
    private val playback: PlaybackController,
    private val client: () -> SubsonicClient?,
    private val account: () -> String,
    /** Must be a Main-dispatcher scope: the MediaController is only usable on the main thread. Network calls in
     * [RadioApi] switch to IO themselves. */
    private val scope: CoroutineScope,
) {
    private val _state = MutableStateFlow(RadioUiState())
    val state: StateFlow<RadioUiState> = _state.asStateFlow()

    /** Station of the current session; null until [start] succeeds. */
    private var stationId: String? = null
    private var fetching = false

    init {
        playback.onTransition = { previousId, fraction ->
            val src = playback.state.value.source
            if (_state.value.active && src is PlaySource.Radio && stationId != null) {
                // Tell the station how the last song went; a DJ break is not scrobbled.
                if (previousId != null && !previousId.startsWith("dj:")) {
                    val sid = stationId!!
                    scope.launch { runCatching { api.feedback(sid, previousId, if (fraction >= 0.5) "played" else "skipped") } }
                }
                if (shouldFetchMore(playback.queue.size, playback.currentIndex()) && !fetching) {
                    val sid = stationId!!
                    fetching = true
                    scope.launch {
                        try {
                            val c = client() ?: return@launch
                            val resp = api.next(sid, 5, recentlyPlayed(playback.queue, playback.currentIndex()))
                            applyMeta(resp)
                            val entries = resp.items.mapNotNull { it.toQueueEntry(c, api::djAudioUrl) }
                            playback.append(entries)
                        } catch (_: Exception) {
                            // The queue simply runs out; a later transition tries again.
                        } finally {
                            fetching = false
                        }
                    }
                }
            } else if (_state.value.active) {
                // The user played something else: the session is no longer on air.
                _state.update { it.copy(active = false) }
            }
        }
    }

    /**
     * Start the session. [fresh] = a new station from [vibe] (blank vibe: the station picks from your favourites);
     * otherwise the saved station is picked back up when it still exists.
     */
    fun start(vibe: String?, fresh: Boolean = !vibe.isNullOrBlank()) = scope.launch {
        _state.update { it.copy(loading = true, error = null) }
        try {
            val c = client() ?: throw IOException("not signed in")
            val key = account()
            val saved = if (fresh) null else prefs.stationId(key)
            val resumed = saved?.let { runCatching { api.station(it) }.getOrNull() }
            val id = resumed?.station_id ?: api.createStation(vibe?.ifBlank { null }).station_id.also { prefs.setStationId(key, it) }
            stationId = id
            val resp = api.next(id, 5, emptyList())
            applyMeta(resp)
            val entries = resp.items.mapNotNull { it.toQueueEntry(c, api::djAudioUrl) }
            if (entries.isEmpty()) throw IOException("station returned no tracks")
            playback.play(entries, 0, shuffle = false, source = PlaySource.Radio(STATION_NAME))
            // Show what the station made of the vibe (artists, genres, exclusions) straight away.
            val st = resumed ?: runCatching { api.station(id) }.getOrNull()
            _state.update {
                it.copy(
                    active = true, loading = false, error = null,
                    vibe = st?.vibe ?: vibe?.ifBlank { null },
                    rules = st?.rules,
                    chat = if (resumed != null) it.chat else emptyList(),
                    title = null,
                )
            }
        } catch (e: Exception) {
            _state.update { it.copy(loading = false, error = e.message) }
        }
    }

    /**
     * Start a station seeded from an artist, album or playlist. It plays through the same session and player as the
     * vibe station, but is not saved: "Resume last station" keeps meaning the Stereo FM station. On any failure the
     * current queue and session are left alone.
     */
    suspend fun startSeeded(seed: RadioSeed): SeedOutcome {
        try {
            val c = client() ?: throw IOException("not signed in")
            val created = api.createStation(null, seed)
            val resp = api.next(created.station_id, 5, emptyList())
            val entries = resp.items.mapNotNull { it.toQueueEntry(c, api::djAudioUrl) }
            if (entries.isEmpty()) return SeedOutcome.NothingToBuild
            stationId = created.station_id
            val title = created.title?.takeIf { it.isNotBlank() } ?: STATION_NAME
            _state.update { it.copy(reasons = emptyMap(), djTexts = emptyMap()) }
            applyMeta(resp)
            playback.play(entries, 0, shuffle = false, source = PlaySource.Radio(title))
            _state.update {
                it.copy(active = true, loading = false, error = null, vibe = null, rules = null, chat = emptyList(), title = title)
            }
            return SeedOutcome.Started
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            if (e is RadioHttpException && e.code == 404) return SeedOutcome.NothingToBuild
            return SeedOutcome.Failed(seedErrorMessage(e))
        }
    }

    /** True when a station was saved for this account (the start screen offers to resume it). */
    suspend fun hasSavedStation(): Boolean = runCatching { prefs.stationId(account()) != null }.getOrDefault(false)

    /** Listener calls in. Appends the line, the reply, and refreshes the upcoming tracks around the call. */
    fun callIn(text: String) {
        val sid = stationId ?: return
        scope.launch {
            _state.update { it.copy(chat = it.chat + ChatLine(fromListener = true, text = text)) }
            try {
                val resp = api.callIn(sid, text, nowPlayingSongId())
                _state.update { it.copy(chat = it.chat + ChatLine(fromListener = false, text = resp.reply), vibe = resp.vibe, rules = resp.rules) }
                val c = client() ?: return@launch
                val next = api.next(sid, 5, recentlyPlayed(playback.queue, playback.currentIndex()))
                applyMeta(next)
                playback.replaceUpcoming(next.items.mapNotNull { it.toQueueEntry(c, api::djAudioUrl) })
            } catch (e: Exception) {
                _state.update { it.copy(chat = it.chat + ChatLine(fromListener = false, text = "Couldn't reach the station: ${e.message}")) }
            }
        }
    }

    /** The song "this" refers to: the current one, or during a DJ break the song just before it. */
    private fun nowPlayingSongId(): String? {
        val q = playback.queue
        val i = playback.currentIndex()
        if (i !in q.indices) return null
        return (i downTo 0).map { q[it].id }.firstOrNull { !it.startsWith("dj:") }
    }

    /** Turn the session off. Playback keeps going; [refreshActive] turns it back off if the source already changed. */
    fun stop() {
        _state.update { it.copy(active = false) }
    }

    /** Re-check "active" against the playback source, for when the user played an album without a transition firing. */
    fun refreshActive() {
        if (_state.value.active && playback.state.value.source !is PlaySource.Radio) {
            _state.update { it.copy(active = false) }
        }
    }

    private fun applyMeta(resp: NextResponse) {
        _state.update { st ->
            st.copy(
                reasons = st.reasons + resp.items.filter { it.reason != null }.associate { it.id to it.reason!! },
                djTexts = st.djTexts + resp.items.filter { it.isDj && it.text != null }.associate { "dj:${it.id}" to it.text!! },
            )
        }
    }

    companion object {
        const val STATION_NAME = "Stereo FM"
    }
}

/** The non-DJ song ids in [queue] up to and including [currentIndex], most recent FIRST (the server seeds from the
 * head of the list), capped at [limit]. */
fun recentlyPlayed(queue: List<QueueEntry>, currentIndex: Int, limit: Int = 20): List<String> =
    queue.take(currentIndex + 1).filter { !it.id.startsWith("dj:") }.map { it.id }.takeLast(limit).reversed()