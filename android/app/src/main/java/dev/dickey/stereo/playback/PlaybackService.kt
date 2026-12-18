package dev.dickey.stereo.playback

import android.content.Intent
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import android.os.Bundle
import androidx.media3.exoplayer.source.ShuffleOrder.DefaultShuffleOrder
import androidx.media3.session.MediaSession
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionResult
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import androidx.media3.session.MediaSessionService
import dev.dickey.stereo.BuildConfig
import dev.dickey.stereo.StereoApp
import dev.dickey.stereo.stats.StatsContext
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * Owns the ExoPlayer and the MediaSession (lock screen, notification, Bluetooth buttons). Foreground while playing.
 * Gapless playback is ExoPlayer's default and is not touched. Scrobbles each track once it is half played.
 */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private var session: MediaSession? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val tracker = ScrobbleTracker()
    /** Outbox writes run one at a time, in order, off the main thread. */
    private val ops = Channel<suspend () -> Unit>(Channel.UNLIMITED)
    private lateinit var recorder: ListenRecorder
    private var widgetUpdater: dev.dickey.stereo.widget.WidgetUpdater? = null

    override fun onCreate() {
        super.onCreate()
        val policy = (application as StereoApp).container.streamPolicy
        // Stream URLs are rewritten as the data source opens them (quality for the current network, seek offset).
        val appContainer = (application as StereoApp).container
        val network = DefaultDataSource.Factory(this)
        // Resolver outermost (it sets the cache key), then the buffer cache, then the network.
        val sources = DefaultMediaSourceFactory(this).setDataSourceFactory(ResolvingDataSource.Factory(appContainer.queueBuffer.factory(network), policy.resolver))
        val gain = GainProcessor()
        val gainLog: (String) -> Unit = { line -> android.util.Log.i(GAIN_LOG_TAG, line) }
        val renderers = GainRenderersFactory(this, gain, gainLog)
        val player = ExoPlayer.Builder(this, renderers, sources)
            .setAudioAttributes(
                AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(),
                /* handleAudioFocus = */ true,
            )
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()
        val seekable = TranscodeSeekPlayer(player, policy)
        val container = (application as StereoApp).container
        scope.launch(Dispatchers.IO) { for (op in ops) runCatching { op() } }
        recorder = ListenRecorder(
            container.playReporter, post = { ops.trySend(it) }, appVersion = BuildConfig.VERSION_NAME,
            flushSoon = { scope.launch(Dispatchers.IO) { runCatching { container.playReporter.flush() } } },
        )
        val rgPrefs = (application as StereoApp).container.replayGainPrefs
        val rg = ReplayGainController(player, gain, settings = { rgPrefs.settings }, fromAlbum = { container.playback.currentSource() == PlaySource.Album }, log = gainLog)
        player.addListener(rg)
        scope.launch { rgPrefs.version.collect { rg.apply("settings") } } // applies to the song playing at once
        player.addListener(scrobbleListener(player, seekable))
        widgetUpdater = dev.dickey.stereo.widget.WidgetUpdater(applicationContext, player).also { player.addListener(it) }
        // "Buffer ahead": fetch the next songs of the queue into the cache while playing.
        prefetcher = QueuePrefetcher(
            scope, player, policy, container.bufferPrefs, container.queueBuffer,
            network,
            networkAllowed = { QueueBuffer.networkAllowed(policy.online(), policy.metered(), container.bufferPrefs.mobileData) },
        ).also { it.start() }
        watchConnection(container)
        session = MediaSession.Builder(this, SkipPlaysPlayer(seekable)).setCallback(callback(player)).build()
        // Retry plays that could not be reported: now (app start), then every 5 minutes.
        scope.launch(Dispatchers.IO) {
            val container = (application as StereoApp).container
            while (isActive) {
                runCatching { container.awaitClient(); container.playReporter.flush() } // wait for the saved sign-in to load first
                delay(5 * 60_000L)
            }
        }
        scope.launch {
            while (isActive) {
                delay(1_000)
                recorder.tick()
                if (player.isPlaying) {
                    scrobble(tracker.onProgress(player.currentMediaItem?.mediaId, seekable.currentPosition, seekable.duration.takeIf { it != C.TIME_UNSET } ?: 0L))
                }
            }
        }
    }

    /** Accepts the one custom command the controller uses to place late-added items in the shuffle order. */
    private fun callback(player: ExoPlayer) = object : MediaSession.Callback {
        override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult =
            MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(
                    MediaSession.ConnectionResult.DEFAULT_SESSION_COMMANDS.buildUpon().add(SessionCommand(CMD_ENQUEUE_SHUFFLE, Bundle.EMPTY)).add(SessionCommand(CMD_SET_ORDER, Bundle.EMPTY)).build(),
                )
                .build()

        override fun onCustomCommand(
            session: MediaSession, controller: MediaSession.ControllerInfo, customCommand: SessionCommand, args: Bundle,
        ): ListenableFuture<SessionResult> {
            if (customCommand.customAction == CMD_ENQUEUE_SHUFFLE) {
                val timeline = player.currentTimeline
                if (player.shuffleModeEnabled && !timeline.isEmpty) {
                    // Walk the current shuffle order, then re-lay it out with the new items where they belong.
                    val order = ArrayList<Int>()
                    var i = timeline.getFirstWindowIndex(true)
                    while (i != C.INDEX_UNSET) { order.add(i); i = timeline.getNextWindowIndex(i, Player.REPEAT_MODE_OFF, true) }
                    val fixed = QueueOps.reorderShuffle(
                        order, args.getInt(ARG_FROM), args.getInt(ARG_COUNT), player.currentMediaItemIndex, args.getBoolean(ARG_NEXT),
                    )
                    if (fixed.size == timeline.windowCount) player.setShuffleOrder(DefaultShuffleOrder(fixed, System.nanoTime()))
                }
                return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
            }
            if (customCommand.customAction == CMD_SET_ORDER) {
                // Up next drag in shuffle mode: the controller sends the whole play order (window indices) it wants.
                val order = args.getIntArray(ARG_ORDER)
                val windows = player.currentTimeline.windowCount
                if (order != null && player.shuffleModeEnabled && order.size == windows && order.sorted() == (0 until windows).toList()) {
                    player.setShuffleOrder(DefaultShuffleOrder(order, System.nanoTime()))
                }
                return Futures.immediateFuture(SessionResult(SessionResult.RESULT_SUCCESS))
            }
            return super.onCustomCommand(session, controller, customCommand, args)
        }
    }

    private fun scrobbleListener(player: Player, seekable: TranscodeSeekPlayer) = object : Player.Listener {
        override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) {
            // A seek in a transcoded stream reloads the same song; that is not a new play.
            if (reason == Player.MEDIA_ITEM_TRANSITION_REASON_PLAYLIST_CHANGED && mediaItem?.mediaId == previousId && seekable.consumeReload()) return
            // The track that just finished by itself (or repeated) counts as played even if the 1 s poll never saw 50%.
            if (reason == Player.MEDIA_ITEM_TRANSITION_REASON_AUTO || reason == Player.MEDIA_ITEM_TRANSITION_REASON_REPEAT) {
                scrobble(tracker.onEnded(previousId))
            }
            tracker.reset()
            previousId = mediaItem?.mediaId
            // The stats listen of the song that just ended closes here; a new one starts when this song is playing.
            recorder.onSong(
                songOf(mediaItem, player), closeReason(reason, mediaItem), player.isPlaying,
                context = { statsContext(player) }, shuffle = statsShuffle(player), offline = { statsOffline(player) },
            )
            // A new song while playing: tell the server what is on now (Linux does the same at track start).
            announced = null
            if (player.isPlaying) announceNowPlaying(mediaItem?.mediaId)
        }

        override fun onIsPlayingChanged(isPlaying: Boolean) {
            recorder.onPlaying(isPlaying, context = { statsContext(player) }, shuffle = statsShuffle(player), offline = { statsOffline(player) })
            if (isPlaying) errorStreak = 0
            if (isPlaying) { if (announced != player.currentMediaItem?.mediaId) announceNowPlaying(player.currentMediaItem?.mediaId) }
            else announced = null // resuming tells the server again
        }

        private var announced: String? = null
        private var errorStreak = 0

        private fun announceNowPlaying(id: String?) {
            announced = id
            nowPlaying(id)
        }

        override fun onPlayerError(error: androidx.media3.common.PlaybackException) {
            // A bad file mid-album: say so and move on, but give up after 2 in a row (same as the Linux app).
            recorder.close("error")
            val title = player.currentMediaItem?.mediaMetadata?.title?.toString()
            android.widget.Toast.makeText(applicationContext, "Couldn't play ${title ?: "this song"}", android.widget.Toast.LENGTH_SHORT).show()
            errorStreak++
            if (errorStreak <= 2 && player.hasNextMediaItem()) {
                player.seekToNextMediaItem()
                player.prepare()
                player.play()
            }
        }

        override fun onPlaybackStateChanged(playbackState: Int) {
            if (playbackState == Player.STATE_ENDED) {
                scrobble(tracker.onEnded(player.currentMediaItem?.mediaId))
                recorder.close("finished")
            }
        }

        private var previousId: String? = null
    }

    private fun nowPlaying(id: String?) {
        if (id == null || id.startsWith("dj:")) return
        val client = (application as StereoApp).container.client() ?: return
        scope.launch(Dispatchers.IO) { runCatching { client.scrobble(id, submission = false) } }
    }

    private fun scrobble(id: String?) {
        if (id == null || id.startsWith("dj:")) return // DJ breaks are not songs; never scrobbled
        // The listen's row in the outbox becomes due; it is sent now and retried until the server takes it, so offline plays are not lost.
        recorder.markScrobbled(id)
    }

    private fun songOf(item: MediaItem?, player: Player): ListenSong? {
        item ?: return null
        val md = item.mediaMetadata
        val ex = md.extras
        val dur = md.durationMs ?: player.duration.takeIf { it != C.TIME_UNSET }
        return ListenSong(item.mediaId, md.title?.toString(), md.artist?.toString(), md.albumTitle?.toString(), ex?.getString("albumId"), ex?.getString("artistId"), dur)
    }

    private fun closeReason(transition: Int, next: MediaItem?): String = when {
        next == null -> "stopped"
        transition == Player.MEDIA_ITEM_TRANSITION_REASON_AUTO || transition == Player.MEDIA_ITEM_TRANSITION_REASON_REPEAT -> "finished"
        transition == Player.MEDIA_ITEM_TRANSITION_REASON_SEEK -> "skipped"
        else -> "replaced"
    }

    private fun statsContext(player: Player): StatsContext? {
        val md = player.currentMediaItem?.mediaMetadata
        val ex = md?.extras
        return ListenContext.of((application as StereoApp).container.playback.currentSource(), ex?.getString("albumId"), md?.albumTitle?.toString(), ex?.getString("artistId"))
    }

    /** Radio ignores shuffle: the flag is kept but not applied, so radio songs are never "shuffled". */
    private fun statsShuffle(player: Player): Boolean =
        player.shuffleModeEnabled && (application as StereoApp).container.playback.currentSource() !is PlaySource.Radio

    private fun statsOffline(player: Player): Boolean {
        val local = player.currentMediaItem?.localConfiguration?.uri?.scheme == "file"
        return local && !(application as StereoApp).container.streamPolicy.online()
    }

    /** Sends the outbox when a connection comes back. */
    private fun watchConnection(container: dev.dickey.stereo.AppContainer) {
        val cm = getSystemService(android.content.Context.CONNECTIVITY_SERVICE) as? android.net.ConnectivityManager ?: return
        runCatching {
            cm.registerDefaultNetworkCallback(object : android.net.ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: android.net.Network) {
                    scope.launch { prefetcher?.onNetworkChanged() }
                    scope.launch(Dispatchers.IO) { runCatching { container.awaitClient(); container.playReporter.flush() } }
                }
                override fun onCapabilitiesChanged(network: android.net.Network, caps: android.net.NetworkCapabilities) {
                    scope.launch { prefetcher?.onNetworkChanged() } // Wi-Fi <-> mobile changes what may be buffered
                }
            }.also { connectionCallback = it })
        }
    }
    private var prefetcher: QueuePrefetcher? = null
    private var connectionCallback: android.net.ConnectivityManager.NetworkCallback? = null

    companion object {
        const val CMD_ENQUEUE_SHUFFLE = "dev.dickey.stereo.ENQUEUE_SHUFFLE"
        const val ARG_FROM = "from"
        const val ARG_COUNT = "count"
        const val ARG_NEXT = "next"
        const val CMD_SET_ORDER = "dev.dickey.stereo.SET_ORDER"
        const val ARG_ORDER = "order"
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession? = session

    override fun onTaskRemoved(rootIntent: Intent?) {
        val player = session?.player
        if (player == null || !player.playWhenReady || player.mediaItemCount == 0) stopSelf()
    }

    override fun onDestroy() {
        // The listen in progress is closed with what was played so far (a hard kill leaves it as app_closed instead).
        runCatching {
            val ms = recorder.playedSoFar()
            val id = recorder.currentUuid
            if (id != null) kotlinx.coroutines.runBlocking(Dispatchers.IO) {
                kotlinx.coroutines.withTimeoutOrNull(1500) { (application as StereoApp).container.playReporter.end(id, ms, "stopped") }
            }
        }
        runCatching { connectionCallback?.let { (getSystemService(android.content.Context.CONNECTIVITY_SERVICE) as android.net.ConnectivityManager).unregisterNetworkCallback(it) } }
        prefetcher?.stop()
        widgetUpdater?.onServiceStopped() // the widget must not keep showing "playing" once the service is gone
        scope.cancel()
        session?.run {
            player.release()
            release()
        }
        session = null
        super.onDestroy()
    }
}
