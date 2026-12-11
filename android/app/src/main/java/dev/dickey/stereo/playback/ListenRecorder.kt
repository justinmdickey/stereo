package dev.dickey.stereo.playback

import dev.dickey.stereo.stats.StatsContext
import dev.dickey.stereo.stats.StatsEvent
import dev.dickey.stereo.stats.StatsSnapshot
import java.time.Instant

/** What the recorder needs to know about the song that started. */
data class ListenSong(
    val id: String,
    val title: String?,
    val artist: String?,
    val album: String?,
    val albumId: String?,
    val artistId: String?,
    val durationMs: Long?,
)

/**
 * Turns playback into stats events (docs/stats-design.md 2.4): one listen per song start, written to the outbox at the
 * start, updated about every 15 s of audio and closed at the end with its reason. "Audio actually played" is the time
 * the player was really playing; pauses and buffering do not count. Runs on the main thread; every outbox write goes
 * through [post], which must run them one at a time in order.
 */
class ListenRecorder(
    private val reporter: PlayReporter,
    /** Runs an outbox write after the ones before it. */
    private val post: (suspend () -> Unit) -> Unit,
    private val monoMs: () -> Long = { android.os.SystemClock.elapsedRealtime() },
    private val wallMs: () -> Long = System::currentTimeMillis,
    /** UTC offset in minutes (east positive, DST-aware) of the device zone at an instant. */
    private val offsetMin: (Long) -> Int = { java.util.TimeZone.getDefault().getOffset(it) / 60_000 },
    private val newId: () -> String = { java.util.UUID.randomUUID().toString() },
    private val appVersion: String = "",
    private val client: String = "Stereo Android",
    /** Starts a flush of the outbox (after a listen closed or a scrobble became due); must not block. */
    private val flushSoon: () -> Unit = {},
) {
    private var song: ListenSong? = null
    private var uuid: String? = null
    private var playing = false
    private var playedMs = 0L
    private var since = 0L
    private var lastWrittenMs = 0L

    /** The id of the listen in progress (the scrobble marks this row). */
    val currentUuid: String? get() = uuid

    private fun elapsed(): Long = playedMs + if (playing && uuid != null) monoMs() - since else 0L

    /** Audio played in the current listen so far. */
    fun playedSoFar(): Long = elapsed()

    /** The player's current song changed (or it was emptied). Closes the previous listen with [reason] first. */
    fun onSong(next: ListenSong?, reason: String, isPlaying: Boolean, context: () -> StatsContext?, shuffle: Boolean, offline: () -> Boolean) {
        close(reason)
        song = next?.takeIf { !it.id.startsWith("dj:") } // DJ breaks are not songs
        playing = false
        if (isPlaying) onPlaying(true, context, shuffle, offline)
    }

    /** Playing or paused. The first time a song plays is when its listen starts. */
    fun onPlaying(isPlaying: Boolean, context: () -> StatsContext?, shuffle: Boolean, offline: () -> Boolean) {
        val s = song ?: return
        if (isPlaying && uuid == null) begin(s, context(), shuffle, offline())
        if (isPlaying == playing) return
        if (isPlaying) since = monoMs() else playedMs += monoMs() - since
        playing = isPlaying
    }

    /** Called about once a second while the service runs: a write about every 15 s of audio. */
    fun tick() {
        val id = uuid ?: return
        val ms = elapsed()
        if (ms - lastWrittenMs < UPDATE_EVERY_MS) return
        lastWrittenMs = ms
        post { reporter.update(id, ms) }
    }

    /** The listen is over. Under 2 s it leaves no event. */
    fun close(reason: String) {
        val id = uuid ?: return
        val ms = elapsed()
        uuid = null
        playedMs = 0
        playing = false
        post { reporter.end(id, ms, reason); flushSoon() }
    }

    /** The song reached the scrobble point: mark this listen's row due (it is sent with the next flush). */
    fun markScrobbled(songId: String) {
        val id = uuid
        post { reporter.scrobbled(id, songId); flushSoon() }
    }

    private fun begin(s: ListenSong, ctx: StatsContext?, shuffle: Boolean, offline: Boolean) {
        val now = wallMs()
        val id = newId()
        uuid = id
        playedMs = 0
        since = monoMs()
        lastWrittenMs = 0
        val event = StatsEvent(
            id = id, trackId = s.id, startedAt = Instant.ofEpochSecond(now / 1000).toString(), tzOffsetMin = offsetMin(now),
            msPlayed = 0, durationMs = s.durationMs, endReason = null, context = ctx, shuffle = shuffle, offline = offline,
            client = client, appVersion = appVersion,
            snapshot = StatsSnapshot(
                title = s.title, artist = s.artist, artists = listOfNotNull(s.artist), album = s.album, albumId = s.albumId,
                artistId = s.artistId, durationMs = s.durationMs,
            ),
        )
        post { reporter.begin(event) }
    }

    companion object { const val UPDATE_EVERY_MS = 15_000L }
}

/** Maps where the queue came from to the event's context (best effort; unknown = omitted). */
object ListenContext {
    fun of(source: PlaySource, albumId: String?, albumName: String?, artistId: String?): StatsContext? = when (source) {
        PlaySource.Album -> albumId?.let { StatsContext("album", it, albumName) }
        is PlaySource.Playlist -> StatsContext("playlist", null, source.name)
        PlaySource.Search -> StatsContext("search")
        is PlaySource.Mix -> StatsContext("mix", null, source.name)
        is PlaySource.Radio -> StatsContext("radio", null, source.name)
        is PlaySource.Artist -> StatsContext("artist", artistId, source.name)
    }
}
