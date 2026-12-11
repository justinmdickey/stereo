package dev.dickey.stereo.playback

import android.content.ComponentName
import android.content.Context
import android.net.Uri
import android.os.Bundle
import androidx.core.content.ContextCompat
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionToken
import dev.dickey.stereo.api.ServerPlayQueue
import dev.dickey.stereo.data.QueueEntry
import dev.dickey.stereo.data.QueueMapper
import dev.dickey.stereo.data.formatQuality
import kotlinx.coroutines.Job
import kotlinx.coroutines.withContext
import kotlinx.coroutines.Dispatchers
import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.download.PlaybackSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** Where the queue was started from, for the "Playing from ..." header on Now Playing. */
sealed interface PlaySource {
    /** The default: the label shows the current song's album. */
    data object Album : PlaySource
    data class Playlist(val name: String) : PlaySource
    data object Search : PlaySource
    /** A generated mix (Rediscover, Daily Mix 1, a genre mix...). */
    data class Mix(val name: String) : PlaySource
    /** A live radio station; its queue is not saved/restored. */
    data class Radio(val name: String) : PlaySource
    /** An artist's whole catalogue, from the artist page. */
    data class Artist(val name: String) : PlaySource
}

/** What the UI shows about playback (mini player, Now Playing, the highlighted track in a list). */
data class PlayerState(
    val mediaId: String? = null,
    val title: String = "",
    val artist: String = "",
    val coverArt: String? = null,
    /** True when the play button should show "pause" (playing, or about to). */
    val playing: Boolean = false,
    val positionMs: Long = 0,
    val durationMs: Long = 0,
    val shuffle: Boolean = false,
    val repeatMode: Int = Player.REPEAT_MODE_OFF,
    val album: String? = null,
    val albumId: String? = null,
    val artistId: String? = null,
    val suffix: String? = null,
    val samplingRate: Int? = null,
    val bitRate: Int? = null,
    val starred: Boolean = false,
    val source: PlaySource = PlaySource.Album,
    /** "FLAC · 44.1 kHz · 1,012 kbps", or "Opus · 128 kbps (from FLAC)" when the server is transcoding this stream. */
    val formatLine: String = "",
) {
    val hasMedia: Boolean get() = mediaId != null
}

/** UI-side handle to the [PlaybackService] through a MediaController. Call on the main thread. */
class PlaybackController(
    private val context: Context,
    private val scope: CoroutineScope,
    /** Path of the downloaded file for a song id, or null to stream it. */
    private val localPath: (String) -> String? = { null },
    /** Where the queue is saved between launches; null = don't persist (tests). */
    private val store: QueueStore? = null,
    /** The signed-in client, waiting for the session to load; null when signed out. Used to rebuild a saved queue. */
    private val client: suspend () -> SubsonicClient? = { null },
    /** Account key ("serverUrl|username") so one account never restores another's queue. */
    private val account: () -> String = { "" },
    /** Streaming quality; null in tests (every stream plays as the original). */
    private val policy: StreamPolicy? = null,
) {
    private val prefs by lazy { context.getSharedPreferences("playback", Context.MODE_PRIVATE) }
    private val _shuffleOn by lazy { MutableStateFlow(prefs.getBoolean(KEY_SHUFFLE, false)) }

    /** The listener's shuffle choice. It sticks across albums, playlists and mixes and launches, like Spotify's. */
    val shuffleOn: StateFlow<Boolean> get() = _shuffleOn

    private val _state = MutableStateFlow(PlayerState())
    val state: StateFlow<PlayerState> = _state.asStateFlow()

    /** Bumped whenever the queue contents change, so screens listing upcoming items recompose. */
    private val _queueVersion = MutableStateFlow(0)
    val queueVersion: StateFlow<Int> = _queueVersion.asStateFlow()
    private var controller: MediaController? = null
    private var connecting = false
    @Volatile private var source: PlaySource = PlaySource.Album
    /** Where the queue came from (the stats event's context is built from it). */
    fun currentSource(): PlaySource = source
    /** Favourite changes made in this session, so the heart stays right whatever the MediaItem extras say. */
    private val starOverrides = mutableMapOf<String, Boolean>()
    /** The queue as handed to [play] (or restored), in queue order; the source of truth for saving. */
    private var current: List<QueueEntry> = emptyList()
    /** What was playing before the last publish, so a transition can report the finished track. */
    private var lastId: String? = null
    private var lastPos = 0L
    private var lastDur = 0L

    /** Play-queue sync with the server (cross-device resume). Active only after the listener has done something here. */
    private val _offer = MutableStateFlow<ResumeOffer?>(null)
    /** Another device's newer queue, waiting for a tap on Resume. */
    val resumeOffer: StateFlow<ResumeOffer?> = _offer.asStateFlow()
    private var syncJob: Job? = null
    private var userActive = false
    private var dirty = false
    private var lastPushed = ""
    private var lastCheckAt = 0L
    private var lastTransitionReason = Player.MEDIA_ITEM_TRANSITION_REASON_AUTO

    private val _sleep = MutableStateFlow(SleepTimerState())
    /** The sleep timer from the Now Playing menu; null-like (inactive) when none is running. */
    val sleepTimer: StateFlow<SleepTimerState> = _sleep.asStateFlow()
    private var sleepJob: Job? = null

    /** Called when the player moves to the next item: the id of the item that was playing, and how much of it was heard. */
    var onTransition: ((previousId: String?, heardFraction: Double) -> Unit)? = null

    private val listener = object : Player.Listener {
        override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) { lastTransitionReason = reason }

        override fun onEvents(player: Player, events: Player.Events) {
            val previousId = lastId
            val heardFraction = if (lastDur > 0) (lastPos.toDouble() / lastDur).coerceIn(0.0, 1.0) else 0.0
            publish()
            if (events.contains(Player.EVENT_TIMELINE_CHANGED)) _queueVersion.value++ // a remote edit or the shuffle order: lists recompose
            if (_sleep.value.endOfSong) sleepAtEndOfSong(events)
            // A seek inside a transcoded stream swaps the item for itself (PLAYLIST_CHANGED, same id): not a track change.
            val reloaded = lastTransitionReason == Player.MEDIA_ITEM_TRANSITION_REASON_PLAYLIST_CHANGED && previousId != null && previousId == lastId
            if (events.contains(Player.EVENT_MEDIA_ITEM_TRANSITION) && !reloaded) onTransition?.invoke(previousId, heardFraction)
            if (events.containsAny(
                    Player.EVENT_MEDIA_ITEM_TRANSITION, Player.EVENT_IS_PLAYING_CHANGED, Player.EVENT_POSITION_DISCONTINUITY,
                    Player.EVENT_SHUFFLE_MODE_ENABLED_CHANGED, Player.EVENT_REPEAT_MODE_CHANGED,
                )
            ) {
                save()
                if (player.isPlaying) userActive = true // the service kept playing while the UI restarted: still this device's queue
                if (events.containsAny(Player.EVENT_MEDIA_ITEM_TRANSITION, Player.EVENT_IS_PLAYING_CHANGED, Player.EVENT_POSITION_DISCONTINUITY)) syncSoon()
            }
        }
    }

    private var restored = false
    private val afterRestore = mutableListOf<() -> Unit>()

    private fun markRestored() {
        restored = true
        afterRestore.toList().also { afterRestore.clear() }.forEach { runCatching(it) }
    }

    /** Runs [block] once connected to the service and the saved queue has been loaded back in (at once if already so). Main thread. */
    fun whenReady(block: () -> Unit) { if (restored) block() else afterRestore += block }

    /** A home-screen widget button. Play with an empty queue resumes the saved one (restore has already run by now). */
    fun widgetCommand(cmd: String) {
        val c = controller ?: return
        if (c.mediaItemCount == 0) return
        when (cmd) {
            dev.dickey.stereo.widget.WidgetIntents.ACTION_PLAY_PAUSE -> togglePlayPause()
            dev.dickey.stereo.widget.WidgetIntents.ACTION_NEXT -> next()
            dev.dickey.stereo.widget.WidgetIntents.ACTION_PREVIOUS -> previous()
        }
    }

    fun connect() {
        if (controller != null || connecting) return
        connecting = true
        val token = SessionToken(context, ComponentName(context, PlaybackService::class.java))
        val future = MediaController.Builder(context, token).buildAsync()
        future.addListener({
            connecting = false
            val c = runCatching { future.get() }.getOrNull() ?: return@addListener
            controller = c
            c.addListener(listener)
            publish()
            scope.launch { restore(c); markRestored(); checkRemote() }
        }, ContextCompat.getMainExecutor(context))
        scope.launch {
            var ticks = 0
            var loops = 0
            while (true) {
                delay(500)
                val playing = controller?.isPlaying == true
                if (playing) {
                    userActive = true
                    publish()
                    if (++ticks % 20 == 0) save() // position every ~10 s while playing
                }
                if (++loops % 60 == 0 && (playing || dirty)) syncNow() // server copy every ~30 s while playing; a failed push retries
            }
        }
    }

    /**
     * The big Play button on an album, playlist or mix: from the top, or from a random song when shuffle is on.
     */
    fun playAll(entries: List<QueueEntry>, source: PlaySource = PlaySource.Album) {
        if (entries.isEmpty()) return
        val shuffle = _shuffleOn.value
        play(entries, if (shuffle) entries.indices.random() else 0, shuffle, source)
    }

    /**
     * Queue = [entries], starting at [startIndex]. Shuffle turns ExoPlayer's shuffle mode on for this queue; it
     * defaults to the listener's choice, so tapping a song in a playlist carries on in shuffle when that's on.
     */
    fun play(entries: List<QueueEntry>, startIndex: Int = 0, shuffle: Boolean = _shuffleOn.value, source: PlaySource = PlaySource.Album) {
        val c = controller ?: return
        if (entries.isEmpty()) return
        this.source = source
        current = entries
        userActive = true
        c.shuffleModeEnabled = shuffle
        setItems(c, entries, startIndex.coerceIn(0, entries.lastIndex), 0)
        c.prepare()
        c.play()
        _queueVersion.value++
    }

    /** Adds [entries] to the end of the queue (radio keeps fetching ahead). */
    fun append(entries: List<QueueEntry>) {
        val c = controller ?: return
        if (entries.isEmpty()) return
        c.addMediaItems(entries.map { it.toMediaItem() })
        current = current + entries
        _queueVersion.value++
        save()
        syncSoon()
    }

    /**
     * "Play next" ([next]) puts [entries] right after the current item; otherwise they go to the end. Nothing playing:
     * just starts them. A radio queue refuses (it is the DJ's order and is refreshed from the server). Main thread only.
     */
    fun enqueue(entries: List<QueueEntry>, next: Boolean): EnqueueResult {
        val c = controller ?: return EnqueueResult.NOT_READY
        if (entries.isEmpty()) return EnqueueResult.QUEUED
        if (c.mediaItemCount == 0) {
            play(entries, 0, _shuffleOn.value, PlaySource.Album)
            return EnqueueResult.STARTED
        }
        if (source is PlaySource.Radio) return EnqueueResult.RADIO
        val at = QueueOps.insertIndex(c.currentMediaItemIndex, c.mediaItemCount, next)
        c.addMediaItems(at, entries.map { it.toMediaItem() })
        current = QueueOps.insert(current, entries, at)
        if (c.shuffleModeEnabled) {
            // Shuffle order is ExoPlayer's; the service lays the new items out right (see PlaybackService).
            c.sendCustomCommand(
                SessionCommand(PlaybackService.CMD_ENQUEUE_SHUFFLE, Bundle.EMPTY),
                Bundle().apply {
                    putInt(PlaybackService.ARG_FROM, at); putInt(PlaybackService.ARG_COUNT, entries.size)
                    putBoolean(PlaybackService.ARG_NEXT, next)
                },
            )
        }
        _queueVersion.value++
        save()
        userActive = true
        syncSoon()
        return EnqueueResult.QUEUED
    }

    /** Drops everything queued after the current item and appends [entries] (radio refreshes its upcoming tracks). */
    fun replaceUpcoming(entries: List<QueueEntry>) {
        val c = controller ?: return
        val from = c.currentMediaItemIndex + 1
        val count = c.mediaItemCount - from
        if (count > 0) c.removeMediaItems(from, count)
        current = if (from in current.indices) current.take(from) else current
        _queueVersion.value++
        append(entries)
    }

    val queue: List<QueueEntry> get() = current

    // ------------------------------------------------------------------ the Up next screen (view and edit the player's queue)

    /** One row of the Up next screen: the queue entry and its window index in the player (the key for edits). */
    data class UpNextItem(val window: Int, val entry: QueueEntry)

    /** What "Undo" puts back after a swipe: the song, where it was in the player, and how many songs after the current one. */
    data class RemovedSong(val entry: QueueEntry, val window: Int, val offset: Int)

    /** The radio's queue is the DJ's order and is refreshed from the server, so it is shown but not edited. */
    val queueEditable: Boolean get() = source !is PlaySource.Radio

    /** Window indices in play order (shuffle order when shuffle is on); the current song's position in it is [currentIndex]. */
    private fun playOrder(c: MediaController): List<Int> {
        val tl = c.currentTimeline
        if (tl.isEmpty) return emptyList()
        val shuffle = c.shuffleModeEnabled
        val out = ArrayList<Int>(tl.windowCount)
        var i = tl.getFirstWindowIndex(shuffle)
        while (i != C.INDEX_UNSET && out.size < tl.windowCount) {
            out.add(i)
            i = tl.getNextWindowIndex(i, Player.REPEAT_MODE_OFF, shuffle)
        }
        return out
    }

    /** The current song first, then what is coming up in play order. Empty when nothing is queued. */
    fun upNext(): List<UpNextItem> {
        val c = controller ?: return emptyList()
        if (c.mediaItemCount == 0 || c.mediaItemCount != current.size) return emptyList()
        val order = playOrder(c)
        val at = order.indexOf(c.currentMediaItemIndex)
        if (at < 0) return emptyList()
        return order.drop(at).mapNotNull { w -> current.getOrNull(w)?.let { UpNextItem(w, it) } }
    }

    /** After any edit: lists recompose, the queue is saved here, and the server copy follows (only if it really changed). */
    private fun queueEdited() {
        _queueVersion.value++
        userActive = true
        save()
        syncSoon()
    }

    private fun setPlayOrder(c: MediaController, order: IntArray) {
        c.sendCustomCommand(
            SessionCommand(PlaybackService.CMD_SET_ORDER, Bundle.EMPTY),
            Bundle().apply { putIntArray(PlaybackService.ARG_ORDER, order) },
        )
    }

    /** Jumps to the [offset]th upcoming song (0 = the one after the current) and plays it. */
    fun playUpcoming(offset: Int) {
        val c = controller ?: return
        val w = upNext().getOrNull(offset + 1)?.window ?: return
        userActive = true
        c.seekTo(w, 0)
        c.play()
    }

    /** Drags the upcoming song at [from] to [to] (both counted after the current song). */
    fun moveUpcoming(from: Int, to: Int) {
        val c = controller ?: return
        if (!queueEditable || from == to || c.mediaItemCount != current.size) return
        val order = playOrder(c)
        val p = order.indexOf(c.currentMediaItemIndex)
        val fromPos = p + 1 + from
        val toPos = p + 1 + to
        if (p < 0 || fromPos !in order.indices || toPos !in order.indices) return
        if (c.shuffleModeEnabled) {
            // The shuffle order is the play order, and ExoPlayer would scatter a moved item in it: set the order ourselves.
            setPlayOrder(c, QueueOps.moveInOrder(order, fromPos, toPos))
        } else {
            // not shuffled: play order = window order
            c.moveMediaItem(order[fromPos], order[toPos])
            current = current.toMutableList().apply { add(order[toPos], removeAt(order[fromPos])) }
        }
        queueEdited()
    }

    /** Swipe: takes the [offset]th upcoming song out of the queue. The result feeds [restoreRemoved] (Undo). */
    fun removeUpcoming(offset: Int): RemovedSong? {
        val c = controller ?: return null
        if (!queueEditable || c.mediaItemCount != current.size) return null
        val item = upNext().getOrNull(offset + 1) ?: return null
        c.removeMediaItem(item.window)
        current = current.toMutableList().apply { removeAt(item.window) }
        queueEdited()
        return RemovedSong(item.entry, item.window, offset)
    }

    /** Undo for [removeUpcoming]: the song comes back where it was (as close as the queue has moved on to allow). */
    fun restoreRemoved(r: RemovedSong) {
        val c = controller ?: return
        if (c.mediaItemCount == 0 || c.mediaItemCount != current.size) return
        val item = r.entry.toMediaItem()
        if (c.shuffleModeEnabled) {
            val at = c.mediaItemCount
            c.addMediaItem(at, item)
            current = current + r.entry
            setPlayOrder(c, QueueOps.placeInOrder(playOrder(c), at, c.currentMediaItemIndex, r.offset))
        } else {
            val at = r.window.coerceIn(c.currentMediaItemIndex + 1, c.mediaItemCount)
            c.addMediaItem(at, item)
            current = QueueOps.insert(current, listOf(r.entry), at)
        }
        queueEdited()
    }

    /** "Clear": drops everything after the current song (it keeps playing) and returns it in play order, for Undo. */
    fun clearUpcoming(): List<QueueEntry> {
        val c = controller ?: return emptyList()
        if (!queueEditable || c.mediaItemCount != current.size) return emptyList()
        val upcoming = upNext().drop(1)
        if (upcoming.isEmpty()) return emptyList()
        upcoming.map { it.window }.sortedDescending().forEach { c.removeMediaItem(it) }
        val gone = upcoming.map { it.window }.toSet()
        current = current.filterIndexed { i, _ -> i !in gone }
        queueEdited()
        return upcoming.map { it.entry }
    }

    /** Undo for [clearUpcoming]: the songs go back on the end of the queue, in their old order. */
    fun restoreUpcoming(entries: List<QueueEntry>) {
        if (entries.isEmpty()) return
        enqueue(entries, next = false)
    }

    // ------------------------------------------------------------------ sleep timer

    /** Starts the timer ([choice]) or turns it off (null). Replaces one that is running. */
    fun setSleepTimer(choice: SleepChoice?) {
        sleepJob?.cancel()
        sleepJob = null
        if (choice == null) { _sleep.value = SleepTimerState(); return }
        val minutes = choice.minutes
        if (minutes == null) { _sleep.value = SleepTimerState(endOfSong = true); return }
        val endAt = android.os.SystemClock.elapsedRealtime() + minutes * 60_000L
        _sleep.value = SleepTimerState(endAtMs = endAt)
        sleepJob = scope.launch {
            delay(minutes * 60_000L)
            sleepFired()
        }
    }

    private fun sleepFired() {
        _sleep.value = SleepTimerState()
        sleepJob = null
        controller?.pause()
        android.widget.Toast.makeText(context, SleepTimerText.FIRED, android.widget.Toast.LENGTH_SHORT).show()
    }

    /** "End of song": the player has just moved on by itself (or run out): stop right there instead of playing the next one. */
    private fun sleepAtEndOfSong(events: Player.Events) {
        val c = controller ?: return
        val advanced = events.contains(Player.EVENT_MEDIA_ITEM_TRANSITION) &&
            (lastTransitionReason == Player.MEDIA_ITEM_TRANSITION_REASON_AUTO || lastTransitionReason == Player.MEDIA_ITEM_TRANSITION_REASON_REPEAT)
        val ended = c.playbackState == Player.STATE_ENDED
        if (advanced || ended) sleepFired()
    }

    fun currentIndex(): Int = controller?.currentMediaItemIndex ?: -1

    fun togglePlayPause() {
        val c = controller ?: return
        userActive = true
        if (c.playbackState == Player.STATE_ENDED) c.seekTo(0)
        if (c.playWhenReady && c.playbackState != Player.STATE_ENDED) c.pause() else c.play()
    }

    /** Optimistic favourite state for the heart; the caller reverts it if the server call fails. */
    fun setStarred(id: String, starred: Boolean) {
        starOverrides[id] = starred
        publish()
    }

    // The session player resumes playback on a skip (SkipPlaysPlayer), so this works from pause too.
    fun next() { userActive = true; controller?.seekToNext() }
    fun previous() { userActive = true; controller?.seekToPrevious() }
    fun seekTo(positionMs: Long) { userActive = true; controller?.seekTo(positionMs) }
    fun toggleShuffle() = setShuffle(!(controller?.shuffleModeEnabled ?: _shuffleOn.value))

    fun setShuffle(on: Boolean) {
        _shuffleOn.value = on
        prefs.edit().putBoolean(KEY_SHUFFLE, on).apply()
        // Radio queues are in DJ order; the choice applies to the next album or playlist instead.
        if (source !is PlaySource.Radio) controller?.shuffleModeEnabled = on
    }

    fun cycleRepeat() {
        val c = controller ?: return
        c.repeatMode = when (c.repeatMode) {
            Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL
            Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE
            else -> Player.REPEAT_MODE_OFF
        }
    }

    /** Sign-out: stop and forget the queue. */
    fun stopAndClear() {
        setSleepTimer(null)
        controller?.run { stop(); clearMediaItems() }
        current = emptyList()
        userActive = false
        _offer.value = null
        store?.clear()
        publish()
    }

    /** Saves the queue, current song, position and modes. Cheap; called on song changes, pause/play, and every ~10 s. */
    private fun save() {
        val c = controller ?: return
        val st = store ?: return
        if (source is PlaySource.Radio) return // radio queues are not restored
        if (current.isEmpty() || c.mediaItemCount != current.size) return
        val snapshot = SavedQueue(
            account = account(),
            entries = current.map { it.toSaved() },
            index = c.currentMediaItemIndex.coerceIn(0, current.lastIndex),
            positionMs = c.currentPosition.coerceAtLeast(0),
            shuffle = c.shuffleModeEnabled,
            repeatMode = c.repeatMode,
            sourceKind = source.kind(),
            sourceName = source.savedName(),
        )
        scope.launch(Dispatchers.IO) { st.save(snapshot) }
    }

    /**
     * After (re)connecting: if the player service is empty (fresh launch, after an update or a kill), load the saved
     * queue back in, paused at the saved spot. If the service is still playing (only the UI restarted), just pick the
     * saved queue up as the one to keep saving.
     */
    private suspend fun restore(c: MediaController) {
        val st = store ?: return
        val saved = withContext(Dispatchers.IO) { st.load() } ?: return
        val api = client() ?: return
        if (saved.account != account()) return
        val entries = saved.entries.map { it.toEntry(api) }
        source = playSource(saved.sourceKind, saved.sourceName)
        if (c.mediaItemCount > 0) {
            if (c.mediaItemCount == entries.size) current = entries
            publish()
            return
        }
        current = entries
        c.shuffleModeEnabled = saved.shuffle
        c.repeatMode = saved.repeatMode
        setItems(c, entries, saved.index.coerceIn(0, entries.lastIndex), saved.positionMs)
        c.prepare() // paused: playWhenReady stays false
        publish()
    }

    /**
     * Sets the queue and the start item. A start position inside a stream the server will transcode can't be seeked
     * to by ExoPlayer, so that item is built to start there (`timeOffset`) instead.
     */
    private fun setItems(c: MediaController, entries: List<QueueEntry>, index: Int, positionMs: Long) {
        val items = entries.map { it.toMediaItem() }.toMutableList()
        var start = positionMs
        val e = entries[index]
        val uri = items[index].localConfiguration?.uri?.toString()
        val q = policy?.current()
        if (positionMs >= 1000 && uri != null && q != null && StreamUrls.isStreamUrl(uri) && StreamUrls.plan(e.suffix, e.bitRate, q).transcode) {
            items[index] = items[index].buildUpon().setUri(StreamUrls.withOffset(uri, (positionMs / 1000).toInt())).build()
            start = 0
        }
        c.setMediaItems(items, index, start)
    }

    // ------------------------------------------------------------------ cross-device resume (play queue on the server)

    /** What is on the server and where it came from, for the "Continue from ..." banner. */
    data class ResumeOffer(val from: String, val title: String, val artist: String, val positionMs: Long, val queue: ServerPlayQueue)

    private fun clientName() = SubsonicClient.CLIENT_NAME

    private fun handledKey(q: ServerPlayQueue) = "${q.changed ?: ""}|${q.changedBy ?: ""}|${q.currentId ?: ""}|${q.positionMs}"

    private fun syncSoon() {
        syncJob?.cancel()
        syncJob = scope.launch { delay(2_000); syncNow() }
    }

    /** Saves the queue to the server now. Never blocks playback; a failure leaves it dirty for the next tick. */
    fun syncNow() {
        val c = controller ?: return
        if (!userActive || store == null) return
        if (source is PlaySource.Radio || current.isEmpty() || c.mediaItemCount != current.size) return
        val ids = current.map { it.id }.filter { !it.startsWith("dj:") }
        val cur = c.currentMediaItem?.mediaId?.takeIf { !it.startsWith("dj:") } ?: return
        val pos = c.currentPosition.coerceAtLeast(0)
        val signature = syncSignature(ids, cur, pos)
        if (signature == lastPushed && !dirty) return
        scope.launch {
            val api = client() ?: return@launch
            try {
                withContext(Dispatchers.IO) { api.savePlayQueue(ids, cur, pos) }
                lastPushed = signature
                dirty = false
            } catch (e: Exception) {
                if (e is kotlinx.coroutines.CancellationException) throw e
                dirty = true // silent; the next tick tries again
            }
        }
    }

    /** The app is leaving the screen: push the current spot (best effort; the process may be frozen right after). */
    fun onBackground() {
        syncJob?.cancel()
        syncNow() // only pushes when something changed since the last save, so an idle app never overwrites a newer queue
    }

    /** The app came back: look for a newer queue from another device if it has been a while. */
    fun onForeground() {
        if (controller == null || System.currentTimeMillis() - lastCheckAt < RECHECK_MS) return
        scope.launch { checkRemote() }
    }

    /** Asks the server for the saved queue and offers it when another client saved it. Silent on any failure. */
    private suspend fun checkRemote() {
        val api = client() ?: return
        if (store == null || account().isEmpty()) return
        lastCheckAt = System.currentTimeMillis()
        val q = runCatching { withContext(Dispatchers.IO) { api.getPlayQueue() } }.getOrNull() ?: return
        val c = controller ?: return
        val handled = prefs.getString(KEY_HANDLED, null)
        val song = q.entries.firstOrNull { it.id == q.currentId } ?: q.entries.first()
        val local = state.value
        if (!ResumeRule.shouldOffer(q, clientName(), handled == handledKey(q), local.mediaId, local.positionMs)) return
        if (c.mediaItemCount == 0) {
            loadResumed(c, api, q) // nothing local at all: load it paused straight away
        } else {
            _offer.value = ResumeOffer(q.changedBy ?: "another device", song.title ?: "Unknown title", song.artist ?: "", q.positionMs, q)
        }
    }

    /** Resume tapped: load the other device's queue paused at its spot (never autoplays). */
    fun resume(q: ServerPlayQueue) {
        scope.launch {
            val c = controller ?: return@launch
            val api = client() ?: return@launch
            loadResumed(c, api, q)
        }
    }

    private fun loadResumed(c: MediaController, api: SubsonicClient, q: ServerPlayQueue) {
        val entries = QueueMapper.entries(q.entries, null, api)
        if (entries.isEmpty()) return
        val idx = entries.indexOfFirst { it.id == q.currentId }.coerceAtLeast(0)
        source = PlaySource.Album
        current = entries
        userActive = true
        c.shuffleModeEnabled = false
        setItems(c, entries, idx, q.positionMs)
        c.prepare() // paused
        prefs.edit().putString(KEY_HANDLED, handledKey(q)).apply()
        _offer.value = null
        _queueVersion.value++
        publish()
        save()
        syncSoon()
    }

    fun resumeOffered() { _offer.value?.let { resume(it.queue) } }

    fun dismissOffer() {
        _offer.value?.let { prefs.edit().putString(KEY_HANDLED, handledKey(it.queue)).apply() }
        _offer.value = null
    }


    private fun publish() {
        val c = controller ?: return
        val item = c.currentMediaItem
        val md = c.mediaMetadata
        val duration = c.duration.takeIf { it != C.TIME_UNSET && it > 0 } ?: md.durationMs ?: 0L
        _state.value = PlayerState(
            mediaId = item?.mediaId,
            title = md.title?.toString().orEmpty(),
            artist = md.artist?.toString().orEmpty(),
            coverArt = md.extras?.getString(EXTRA_COVER),
            playing = c.playWhenReady && c.playbackState != Player.STATE_ENDED && c.playbackState != Player.STATE_IDLE,
            positionMs = c.currentPosition.coerceAtLeast(0),
            durationMs = duration,
            shuffle = c.shuffleModeEnabled,
            repeatMode = c.repeatMode,
            album = md.albumTitle?.toString(),
            albumId = md.extras?.getString(EXTRA_ALBUM_ID),
            artistId = md.extras?.getString(EXTRA_ARTIST_ID),
            suffix = md.extras?.getString(EXTRA_SUFFIX),
            samplingRate = md.extras?.getInt(EXTRA_SAMPLING_RATE, 0)?.takeIf { it > 0 },
            bitRate = md.extras?.getInt(EXTRA_BIT_RATE, 0)?.takeIf { it > 0 },
            starred = item?.mediaId?.let { starOverrides[it] } ?: (md.extras?.getBoolean(EXTRA_STARRED) ?: false),
            source = source,
            formatLine = formatLine(item?.mediaId, md.extras?.getString(EXTRA_SUFFIX), md.extras?.getInt(EXTRA_SAMPLING_RATE, 0)?.takeIf { it > 0 }, md.extras?.getInt(EXTRA_BIT_RATE, 0)?.takeIf { it > 0 }),
        )
        lastId = item?.mediaId
        lastPos = c.currentPosition.coerceAtLeast(0)
        lastDur = duration
    }

    /** The honest format line: what the server is actually sending, not what the file on disk is. */
    private fun formatLine(mediaId: String?, suffix: String?, samplingRate: Int?, bitRate: Int?): String {
        val original = formatQuality(suffix, samplingRate, bitRate)
        val opened = policy?.openedAs(mediaId) ?: return original
        return StreamUrls.describe(original, opened.transcoded, opened.quality, suffix)
    }

    private fun QueueEntry.toMediaItem(): MediaItem {
        val meta = MediaMetadata.Builder()
            .setTitle(title)
            .setArtist(artist)
            .setAlbumTitle(album)
            .setArtworkUri(artworkUrl?.let(Uri::parse))
            .setExtras(Bundle().apply {
                putString(EXTRA_COVER, coverArt)
                putString(EXTRA_ALBUM_ID, albumId)
                putString(EXTRA_ARTIST_ID, artistId)
                putString(EXTRA_SUFFIX, suffix)
                putInt(EXTRA_SAMPLING_RATE, samplingRate ?: 0)
                putInt(EXTRA_BIT_RATE, bitRate ?: 0)
                putBoolean(EXTRA_STARRED, starred)
                replayGain?.let { putString(EXTRA_REPLAY_GAIN, it.toJson()) }
            })
            .apply { durationSec?.let { setDurationMs(it * 1000L) } }
            .build()
        return MediaItem.Builder().setMediaId(id).setUri(PlaybackSource.choose(if (StreamUrls.isStreamUrl(streamUrl)) StreamUrls.withHints(streamUrl, suffix, bitRate) else streamUrl, localPath(id)).uri).setMediaMetadata(meta).build()
    }

    private companion object {
        private const val KEY_SHUFFLE = "shuffle"
        private const val KEY_HANDLED = "handled_remote_queue"
        /** Look for another device's queue again when the app returns after at least this long. */
        const val RECHECK_MS = 5 * 60_000L
        const val EXTRA_COVER = "coverArt"
        const val EXTRA_ALBUM_ID = "albumId"
        const val EXTRA_ARTIST_ID = "artistId"
        const val EXTRA_SUFFIX = "suffix"
        const val EXTRA_SAMPLING_RATE = "samplingRate"
        const val EXTRA_BIT_RATE = "bitRate"
        const val EXTRA_STARRED = "starred"
    }
}

/**
 * What was last pushed, to skip a save when nothing changed: a hash of the whole id list (reorders and removals count,
 * not just the length), the current song, and the position in 5 s steps. Same rule as the Linux app.
 */
fun syncSignature(ids: List<String>, current: String, positionMs: Long): String = "${ids.hashCode()}|$current|${positionMs / 5_000}"

/** Whether another device's saved queue is worth offering (pure, so the rules are unit-tested). */
object ResumeRule {
    /**
     * Offer it when a different client saved it last (the server's history is linear: had this device saved after
     * that client, `changedBy` would be this one), the user has not already answered for this very state, and it is
     * not just where this device already is.
     */
    fun shouldOffer(q: ServerPlayQueue, ownClient: String, alreadyHandled: Boolean, localMediaId: String?, localPositionMs: Long): Boolean {
        if (q.entries.isEmpty() || alreadyHandled) return false
        if (q.changedBy == ownClient) return false
        if (localMediaId != null && localMediaId == q.currentId && kotlin.math.abs(localPositionMs - q.positionMs) < 5_000) return false
        return true
    }
}
