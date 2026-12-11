package dev.dickey.stereo.playback

import dev.dickey.stereo.api.SubsonicException
import dev.dickey.stereo.stats.PlaysReply
import dev.dickey.stereo.stats.StatsEvent
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import java.io.File
import java.io.IOException

/**
 * One listen in the durable outbox. It carries two deliveries with their own flags: the Subsonic scrobble (at 50 %, as
 * ever) and the stats event (every listen of 2 s or more). The row goes away when both are done.
 *
 * Rows written before stats existed have only [id], [timeMs] and [account]; their defaults make them plain scrobbles.
 */
@Serializable
data class PendingPlay(
    /** The song id. */
    val id: String,
    /** Scrobble time (epoch ms): when the song counted as played. */
    val timeMs: Long,
    val account: String = "",
    /** The listen id (also the stats event id); "" on a row from before stats. */
    val uuid: String = "",
    /** True once the song reached the scrobble point; rows from before stats are always due. */
    val scrobbleDue: Boolean = true,
    val scrobbleDone: Boolean = false,
    val stats: StatsEvent? = null,
    val statsDone: Boolean = false,
    /** Still playing (or killed mid-song): not sent until it is closed. */
    val open: Boolean = false,
) {
    val key: String get() = uuid.ifEmpty { "$id@$timeMs" }
    val scrobblePending: Boolean get() = scrobbleDue && !scrobbleDone
    val statsPending: Boolean get() = stats != null && !statsDone && !open
    /** Nothing left to deliver and not still playing. */
    val finished: Boolean get() = !open && !scrobblePending && !(stats != null && !statsDone)
}

/** The unsent plays, in one small JSON file written atomically. Survives a kill, a reboot and an update. */
class PendingPlayStore(private val file: File) {
    private val json = Json { ignoreUnknownKeys = true; explicitNulls = false }
    private val serializer = ListSerializer(PendingPlay.serializer())

    @Synchronized
    fun load(): List<PendingPlay> = runCatching { json.decodeFromString(serializer, file.readText()) }.getOrDefault(emptyList())

    @Synchronized
    fun save(plays: List<PendingPlay>) {
        runCatching {
            if (plays.isEmpty()) { file.delete(); return }
            file.parentFile?.mkdirs()
            val tmp = File(file.path + ".tmp")
            tmp.writeText(json.encodeToString(serializer, plays))
            if (!tmp.renameTo(file)) { file.delete(); tmp.renameTo(file) }
        }
    }
}

/** Result of one stats batch: the ids the server is finished with. */
typealias StatsSender = suspend (List<StatsEvent>) -> PlaysReply

/**
 * Plays that could not be reported (offline, server down) are kept and sent later instead of dropped, so offline
 * listening still counts toward "Jump back in", the mixes and the stats. Every listen is written to disk when the song
 * starts, updated while it plays and closed at the end; then it is sent: a scrobble per play at 50 %, a stats event per
 * listen. A failure leaves it queued for the next attempt (next song, app start, every 5 minutes, regaining a
 * connection). Same rule as the Linux app.
 */
class PlayReporter(
    private val store: PendingPlayStore,
    /** Sends one scrobble; throws when it could not be delivered. */
    private val send: suspend (id: String, timeMs: Long) -> Unit,
    /** "serverUrl|username" of the signed-in account, "" while signed out or loading: a play is only sent to its own account. */
    private val account: () -> String = { "" },
    private val now: () -> Long = System::currentTimeMillis,
    /** Sends a batch of stats events; null = no stats service wired (events are kept). */
    private val sendStats: StatsSender? = null,
) {
    private val lock = kotlinx.coroutines.sync.Mutex()
    private val flushLock = kotlinx.coroutines.sync.Mutex()
    private var recovered = false

    private fun <T> locked(block: (MutableList<PendingPlay>) -> T): T {
        val rows = PendingPlayQueue.prune(store.load(), now()).toMutableList()
        val r = block(rows)
        store.save(rows)
        return r
    }

    private suspend fun <T> withRows(block: (MutableList<PendingPlay>) -> T): T {
        lock.lock()
        try {
            if (!recovered) { recovered = true; recoverRows() }
            return locked(block)
        } finally { lock.unlock() }
    }

    /** A kill or a crash leaves open rows behind; they are closed with the last ms_played the app wrote. */
    private fun recoverRows() = locked { rows ->
        for (i in rows.indices.reversed()) {
            val p = rows[i]
            if (!p.open) continue
            val e = p.stats
            if (e == null || e.msPlayed < MIN_LISTEN_MS) {
                if (p.scrobblePending) rows[i] = p.copy(open = false, stats = null) else rows.removeAt(i)
            } else rows[i] = p.copy(open = false, stats = e.copy(endReason = "app_closed"))
        }
    }

    /** A song counted as played just now (no stats event): queue it, then try to send everything that is waiting. */
    suspend fun report(id: String) {
        withRows { rows -> addRow(rows, PendingPlay(id, now(), account())) }
        flush()
    }

    /** A song started: its listen row exists from now on, so a killed app still leaves it. */
    suspend fun begin(event: StatsEvent) {
        withRows { rows -> addRow(rows, PendingPlay(event.trackId, now(), account(), uuid = event.id, scrobbleDue = false, stats = event, open = true)) }
    }

    /** About every 15 s: the audio played so far. */
    suspend fun update(uuid: String, msPlayed: Long) {
        withRows { rows ->
            val i = rows.indexOfFirst { it.uuid == uuid && it.open }
            if (i >= 0) rows[i] = rows[i].let { p -> p.copy(stats = p.stats?.copy(msPlayed = msPlayed)) }
        }
    }

    /** The listen is over: close the row with its final audio time and reason. Under 2 s it is no event at all. */
    suspend fun end(uuid: String, msPlayed: Long, reason: String) {
        withRows { rows ->
            val i = rows.indexOfFirst { it.uuid == uuid }
            if (i < 0) return@withRows
            val p = rows[i]
            if (msPlayed < MIN_LISTEN_MS) {
                if (p.scrobblePending) rows[i] = p.copy(open = false, stats = null) else rows.removeAt(i)
            } else rows[i] = p.copy(open = false, stats = p.stats?.copy(msPlayed = msPlayed, endReason = reason))
        }
    }

    /** The song reached the scrobble point (50 %, or ended): due now, with this time. Unknown listen = a plain scrobble row. The caller flushes. */
    suspend fun scrobbled(uuid: String?, id: String) {
        withRows { rows ->
            val i = if (uuid == null) -1 else rows.indexOfFirst { it.uuid == uuid }
            if (i >= 0) rows[i] = rows[i].copy(scrobbleDue = true, timeMs = now())
            else addRow(rows, PendingPlay(id, now(), account()))
        }
    }

    /** Sends what is waiting; oldest first, one flush at a time. Stats go in batches of [BATCH]. */
    suspend fun flush() {
        flushLock.lock()
        try {
            flushScrobbles()
            flushStats()
        } finally { flushLock.unlock() }
    }

    private suspend fun flushScrobbles() {
        val who = account()
        if (who.isEmpty()) return // signed out or still loading: keep everything
        val due = withRows { rows -> rows.filter { it.scrobblePending } }
        for (p in due) {
            try {
                if (p.account == who) send(p.id, p.timeMs) // another account's play is dropped, never sent to this one
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                if (PendingPlayQueue.worthRetrying(e)) return // still offline or the server is down: keep it
                // a definitive refusal would never succeed: drop it and carry on
            }
            withRows { rows -> mark(rows, setOf(p.key)) { it.copy(scrobbleDone = true) } }
        }
    }

    private suspend fun flushStats() {
        val sender = sendStats ?: return
        val who = account()
        if (who.isEmpty()) return
        while (true) {
            val batch = withRows { rows -> rows.filter { it.statsPending && it.account == who }.take(BATCH) }
            // Another account's events are never sent to this one.
            val foreign = withRows { rows -> rows.filter { it.statsPending && it.account != who }.map { it.key }.toSet() }
            if (foreign.isNotEmpty()) withRows { rows -> mark(rows, foreign) { it.copy(statsDone = true) } }
            if (batch.isEmpty()) return
            val done: Set<String> = try {
                val reply = sender(batch.mapNotNull { it.stats })
                reply.doneIds()
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                if (PendingPlayQueue.worthRetrying(e)) return
                batch.map { it.uuid }.toSet() // a definitive refusal of the whole batch (400, 422): it would never succeed
            }
            // Ids the server did not mention stay queued; they are tried again with the next batch.
            val keys = batch.filter { it.uuid in done }.map { it.key }.toSet()
            if (keys.isEmpty()) return
            withRows { rows -> mark(rows, keys) { it.copy(statsDone = true) } }
        }
    }

    private fun mark(rows: MutableList<PendingPlay>, keys: Set<String>, change: (PendingPlay) -> PendingPlay) {
        for (i in rows.indices.reversed()) {
            if (rows[i].key !in keys) continue
            val n = change(rows[i])
            if (n.finished) rows.removeAt(i) else rows[i] = n
        }
    }

    private fun addRow(rows: MutableList<PendingPlay>, play: PendingPlay) {
        val next = PendingPlayQueue.add(rows, play)
        rows.clear(); rows.addAll(next)
    }

    fun pendingCount(): Int = store.load().size

    /** Final listens not yet delivered to the stats service for [who] (the "n plays not synced yet" overlay). */
    fun unsyncedStats(who: String): List<StatsEvent> = store.load().filter { it.statsPending && it.account == who }.mapNotNull { it.stats }

    companion object {
        const val MIN_LISTEN_MS = 2_000L
        const val BATCH = 200
    }
}

/** The pure rules of the pending-play queue. */
object PendingPlayQueue {
    /** Stats events kept at most; the oldest go first. */
    const val MAX = 2000

    /** A play that has waited longer than this (30 days) is dropped; it keeps its original timestamp until then. */
    const val MAX_AGE_MS = 30L * 24 * 60 * 60 * 1000

    /** Drops rows older than [MAX_AGE_MS] relative to [nowMs]. Order is kept. */
    fun prune(queue: List<PendingPlay>, nowMs: Long): List<PendingPlay> =
        if (queue.none { nowMs - it.timeMs > MAX_AGE_MS }) queue else queue.filter { nowMs - it.timeMs <= MAX_AGE_MS }

    /** Appends [play] (a repeat of the same listen is ignored); past [MAX] the oldest are dropped. */
    fun add(queue: List<PendingPlay>, play: PendingPlay): List<PendingPlay> {
        if (play in queue || (play.uuid.isNotEmpty() && queue.any { it.uuid == play.uuid })) return queue
        return (queue + play).takeLast(MAX)
    }

    /**
     * Network trouble, a server error, a rate limit or a missing stats server is worth another try; any other refusal
     * is final. 401 and 404 from the stats service keep the events (sign-in problem, server not there yet).
     */
    fun worthRetrying(e: Exception): Boolean = when (e) {
        is IOException -> true
        is dev.dickey.stereo.stats.StatsHttpException -> e.code >= 500 || e.code in setOf(401, 404, 408, 429)
        is SubsonicException -> {
            val m = Regex("""HTTP (\d{3})""").find(e.message.orEmpty())?.groupValues?.get(1)?.toInt()
            // 40..44 are Subsonic's wrong-credentials codes: the account may be signed in again later
            if (m != null) m >= 500 || m == 408 || m == 429 else e.code in 40..44
        }
        else -> false
    }
}
