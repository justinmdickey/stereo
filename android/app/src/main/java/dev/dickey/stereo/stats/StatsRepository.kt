package dev.dickey.stereo.stats

import kotlinx.serialization.Serializable
import kotlinx.serialization.SerialName
import java.io.File

/**
 * The one offline file: the last bundle (with its etag), when it was fetched and last checked, the live-fetched
 * coverage, the Wrapped listing and every Wrapped deck the listener viewed, keyed by period. Tied to the account that
 * fetched it.
 */
@Serializable
data class StatsCache(
    val account: String = "",
    val bundle: Bundle? = null,
    /** Epoch ms the bundle body last changed. */
    @SerialName("fetched_at") val fetchedAt: Long = 0,
    /** Epoch ms the server last confirmed it (a 200 or a 304). */
    @SerialName("checked_at") val checkedAt: Long = 0,
    val coverage: Coverage? = null,
    @SerialName("wrapped_list") val wrappedList: WrappedList? = null,
    val decks: Map<String, WrappedDeck> = emptyMap(),
)

/** What a refresh found. */
enum class RefreshResult { Updated, Unchanged }

/** Reads and writes `stats-bundle.json`, and talks to the service. Cache first, then the network. */
class StatsRepository(
    private val api: StatsApi,
    private val file: File,
    private val account: () -> String,
    private val nowMs: () -> Long = System::currentTimeMillis,
) {
    private val lock = Any()

    /** The cache for the signed-in account, or null (none yet, unreadable, or another account's). */
    fun cache(): StatsCache? = synchronized(lock) {
        val c = runCatching { StatsJson.decodeFromString(StatsCache.serializer(), file.readText()) }.getOrNull() ?: return null
        c.takeIf { it.account == account() }
    }

    private fun update(change: (StatsCache) -> StatsCache) = synchronized(lock) {
        val base = runCatching { StatsJson.decodeFromString(StatsCache.serializer(), file.readText()) }.getOrNull()
            ?.takeIf { it.account == account() } ?: StatsCache(account = account())
        val next = change(base)
        runCatching {
            file.parentFile?.mkdirs()
            val tmp = File(file.path + ".tmp")
            tmp.writeText(StatsJson.encodeToString(StatsCache.serializer(), next))
            if (!tmp.renameTo(file)) { file.delete(); tmp.renameTo(file) }
        }
        next
    }

    /**
     * GET bundle?have=<etag>. 304 keeps the cache and bumps the checked time; 200 replaces it. Network and server
     * errors propagate: the caller shows the cache and says "offline".
     */
    suspend fun refreshBundle(): RefreshResult {
        val have = cache()?.bundle?.etag
        return when (val r = api.bundle(have)) {
            BundleResult.NotModified -> {
                update { it.copy(checkedAt = nowMs()) }
                RefreshResult.Unchanged
            }
            is BundleResult.Fresh -> {
                update { it.copy(bundle = r.bundle, fetchedAt = nowMs(), checkedAt = nowMs()) }
                RefreshResult.Updated
            }
        }
    }

    /** Background refresh: at most once a day, and only when there is a cache or none at all; errors are silent. */
    suspend fun refreshDaily() {
        val c = cache()
        if (c != null && nowMs() - c.checkedAt < DAY_MS) return
        runCatching { refreshBundle() }
    }

    /** Coverage is fetched live and cached in the same file; the cache answers when the fetch fails. */
    suspend fun coverage(): Coverage? = try {
        api.coverage().also { cov -> update { it.copy(coverage = cov) } }
    } catch (e: Exception) {
        if (e is kotlinx.coroutines.CancellationException) throw e
        cache()?.coverage
    }

    suspend fun wrappedList(): WrappedList? = try {
        api.wrappedList().also { l -> update { it.copy(wrappedList = l) } }
    } catch (e: Exception) {
        if (e is kotlinx.coroutines.CancellationException) throw e
        cache()?.wrappedList
    }

    /** A deck, live when reachable (and cached), else the cached copy; null when neither. */
    suspend fun deck(period: String): WrappedDeck? = try {
        api.wrappedDeck(period).also { d -> update { it.copy(decks = it.decks + (period to d)) } }
    } catch (e: Exception) {
        if (e is kotlinx.coroutines.CancellationException) throw e
        cache()?.decks?.get(period)
    }

    companion object {
        const val DAY_MS = 24 * 3600 * 1000L
        const val FILE_NAME = "stats-bundle.json"
    }
}
