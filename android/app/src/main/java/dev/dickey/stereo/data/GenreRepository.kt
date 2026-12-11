package dev.dickey.stereo.data

import dev.dickey.stereo.radio.RadioApi
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File

/**
 * The server's cleaned genres ([GenreStore]) for the Library: the disk cache first ([load]), a background refresh when the
 * Library opens ([refreshIfStale], at most every [GenreClean.REFRESH_SECS]), and [store] changes when the version does, so
 * every view that reads it rebuilds. A server that is down or not ready leaves the store as it was (null = raw tags and the
 * built-in table, as before).
 */
class GenreRepository(
    private val api: RadioApi,
    private val file: File,
    /** Radio server + account: the cache is only read back for the same ones. */
    private val key: () -> String,
    private val clock: () -> Long = { System.currentTimeMillis() / 1000 },
    private val elapsed: () -> Long = { System.nanoTime() / 1_000_000 },
    /** Runs before each load/refresh (the container refreshes the radio URL from its prefs here). */
    private val prepare: suspend () -> Unit = {},
    private val fetch: suspend (String, List<Pair<String, String>>) -> kotlinx.serialization.json.JsonObject = { p, q -> api.genresJson(p, q) },
) {
    private val _store = MutableStateFlow<GenreStore?>(null)
    val store: StateFlow<GenreStore?> = _store.asStateFlow()
    private val lock = Mutex()
    private var loadedFor: String? = null
    private var checkedAt = Long.MIN_VALUE

    /** Reads the disk cache once per account (no-op afterwards). */
    suspend fun load() = lock.withLock { loadLocked() }

    private suspend fun loadLocked() {
        prepare()
        val k = key()
        if (loadedFor == k) return
        loadedFor = k
        checkedAt = Long.MIN_VALUE
        _store.value = withContext(Dispatchers.IO) { runCatching { file.readText() }.getOrNull()?.let { GenreClean.decode(it, k) } }
    }

    /** Asks the server whether the genres changed (nothing if it did less than [GenreClean.REFRESH_SECS] ago). */
    suspend fun refreshIfStale() = lock.withLock {
        loadLocked()
        val t = elapsed()
        if (checkedAt != Long.MIN_VALUE && t - checkedAt < GenreClean.REFRESH_SECS * 1000) return@withLock
        checkedAt = t
        val k = key()
        try {
            when (val r = GenreClean.refresh(fetch, _store.value, k, clock())) {
                is GenreClean.Refresh.Updated -> {
                    withContext(Dispatchers.IO) { runCatching { file.parentFile?.mkdirs(); file.writeText(GenreClean.encode(r.store)) } }
                    _store.value = r.store
                }
                else -> {}
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            // unreachable or an error answer: what is cached stays
        }
    }
}
