package dev.dickey.stereo.ui.stats

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.dickey.stereo.AppContainer
import dev.dickey.stereo.stats.Coverage
import dev.dickey.stereo.stats.RangeChoice
import dev.dickey.stereo.stats.StatsOverlay
import dev.dickey.stereo.stats.StatsRepository
import dev.dickey.stereo.stats.Summary
import dev.dickey.stereo.stats.WrappedList
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.time.LocalDate

/** What the Stats page shows. [phase] decides between the first-open states and the page. */
data class StatsUi(
    val range: RangeChoice = RangeChoice.Default,
    val phase: Phase = Phase.Loading,
    /** The summary for [range]; null while a custom range loads or when it needs a connection. */
    val summary: Summary? = null,
    val rangeNeedsConnection: Boolean = false,
    val coverage: Coverage? = null,
    val wrapped: WrappedList? = null,
    /** The server could not be reached: the page is the cached one. */
    val offline: Boolean = false,
    /** Bundle generated_at (epoch seconds); 0 when unknown. */
    val updatedAtSec: Long = 0,
    val overlay: StatsOverlay.Result = StatsOverlay.Result(0, 0, 0),
    val today: LocalDate = LocalDate.now(),
    /** The Spotify history is switched off: these are only the plays Stereo counted itself. */
    val ownOnly: Boolean = false,
) {
    enum class Phase { Loading, NeedsConnection, Ready }
}

/**
 * Cached bundle first, then the network: the page opens at once from [repo]'s file, GETs bundle?have=<etag>, and
 * redraws when the answer is a new pack (a 304 keeps it). While that fails the page says "offline" and it is tried again
 * soon. Custom ranges are fetched live.
 */
class StatsViewModel(private val container: AppContainer, private val repo: StatsRepository) : ViewModel() {
    private val prefs = container.statsPrefs
    private val _ui = MutableStateFlow(StatsUi(range = prefs.range.value, ownOnly = repo.api.ownOnly))
    val ui: StateFlow<StatsUi> = _ui.asStateFlow()
    private val live = mutableMapOf<String, Summary>()
    private var refreshing: Job? = null

    init { open() }

    private fun open() {
        _ui.update { it.copy(today = LocalDate.now()) }
        showCached()
        startRefresh()
    }

    private fun startRefresh() {
        refreshing?.cancel()
        refreshing = viewModelScope.launch { StatsRepository.retrying { refresh() } }
    }

    fun retry() {
        _ui.update { it.copy(phase = if (it.summary == null) StatsUi.Phase.Loading else it.phase) }
        startRefresh()
    }

    private suspend fun refresh() {
        try { container.playReporter.flush() } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        val cov = viewModelScope.async { repo.coverage() }
        val list = viewModelScope.async { repo.wrappedList() }
        var failure: Exception? = null
        try {
            repo.refreshBundle()
            live.clear()
        } catch (e: CancellationException) { throw e } catch (e: Exception) { failure = e }
        val offline = failure != null
        _ui.update { it.copy(offline = offline, coverage = cov.await() ?: it.coverage, wrapped = list.await() ?: it.wrapped) }
        showCached()
        if (offline && repo.cache()?.bundle == null) _ui.update { it.copy(phase = StatsUi.Phase.NeedsConnection) }
        failure?.let { throw it }
    }

    /** Draws the page for the current range from the cache (or a live custom fetch). */
    private fun showCached() {
        val cache = repo.cache()
        val range = _ui.value.range
        val bundle = cache?.bundle
        if (bundle == null) {
            _ui.update { it.copy(coverage = cache?.coverage ?: it.coverage, wrapped = cache?.wrappedList ?: it.wrapped) }
            return
        }
        val s = if (range is RangeChoice.Custom) live[range.key] else bundle.ranges[range.param] ?: live[range.key]
        _ui.update {
            it.copy(
                phase = StatsUi.Phase.Ready, summary = s, rangeNeedsConnection = false,
                coverage = it.coverage ?: cache.coverage, wrapped = it.wrapped ?: cache.wrappedList,
                updatedAtSec = bundle.generatedAt,
            )
        }
        recompute()
        if (s == null) viewModelScope.launch { fetchLive(range) }
    }

    /** A range the bundle does not hold (hand-picked dates; a month the pack lacks) comes from the server. */
    private suspend fun fetchLive(range: RangeChoice) {
        val s = try {
            when (range) {
                is RangeChoice.Custom -> repo.summary("custom", range.from.toString(), range.to.toString())
                else -> repo.summary(range.param)
            }
        } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
        if (_ui.value.range != range) return
        if (s == null) { _ui.update { it.copy(rangeNeedsConnection = true, offline = true) }; return }
        live[range.key] = s
        _ui.update { it.copy(summary = s, rangeNeedsConnection = false, phase = StatsUi.Phase.Ready) }
        recompute()
    }

    fun selectRange(r: RangeChoice) {
        prefs.setRange(r)
        _ui.update { it.copy(range = r, summary = null, rangeNeedsConnection = false) }
        showCached()
    }

    /** Plays still in the outbox are added to the hero for the ranges that end today. */
    fun recompute() {
        val s = _ui.value.summary
        val range = _ui.value.range
        val who = container.accountKey()
        val events = container.playReporter.unsyncedStats(who)
        val today = LocalDate.now()
        val o = if (s == null) StatsOverlay.Result(0, 0, 0) else StatsOverlay.compute(range, s.from, s.to, events, today)
        _ui.update { it.copy(overlay = o, today = today) }
    }
}
