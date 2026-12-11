package dev.dickey.stereo.widget

import android.content.Context
import androidx.glance.appwidget.updateAll
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import coil3.SingletonImageLoader
import coil3.request.ImageRequest
import coil3.request.allowHardware
import coil3.size.Size
import coil3.toBitmap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Lives in the playback service and listens to the player itself (no polling): when the song or the playing state
 * changes it saves a snapshot and redraws the widgets. Position ticks are not events here, so the progress bar is not shown.
 */
class WidgetUpdater(private val context: Context, private val player: Player) : Player.Listener {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val store = WidgetStore(context)
    private var last: WidgetSnapshot? = store.load()

    override fun onEvents(player: Player, events: Player.Events) {
        if (!events.containsAny(
                Player.EVENT_MEDIA_ITEM_TRANSITION, Player.EVENT_IS_PLAYING_CHANGED, Player.EVENT_PLAY_WHEN_READY_CHANGED,
                Player.EVENT_PLAYBACK_STATE_CHANGED, Player.EVENT_MEDIA_METADATA_CHANGED, Player.EVENT_TIMELINE_CHANGED,
            )
        ) return
        val item = player.currentMediaItem
        val md = player.mediaMetadata
        val raw = WidgetSnapshot(
            mediaId = item?.mediaId,
            title = md.title?.toString().orEmpty(),
            artist = md.artist?.toString().orEmpty(),
            playing = player.playWhenReady && (player.playbackState == Player.STATE_READY || player.playbackState == Player.STATE_BUFFERING),
        )
        val snap = WidgetDiff.accept(last, raw)
        val art = item?.let(::artworkUrl)
        val coverMissing = WidgetCover.shouldFetch(store.coverFor(), snap.mediaId)
        if (!WidgetDiff.needsUpdate(last, snap) && !(coverMissing && art != null)) return
        last = snap
        scope.launch {
            store.save(snap)
            redraw(context)
            if (snap.mediaId != null && WidgetCover.shouldFetch(store.coverFor(), snap.mediaId)) {
                // The network may not be up yet right after a cold start: try a few times, never clearing the old cover.
                repeat(3) { i ->
                    if (i > 0) delay(3000)
                    store.saveCover(snap.mediaId, fetchCover(art))
                    if (!WidgetCover.shouldFetch(store.coverFor(), snap.mediaId)) { redraw(context); return@launch }
                }
            }
        }
    }

    private fun artworkUrl(item: MediaItem): String? = item.mediaMetadata.artworkUri?.toString()

    private suspend fun fetchCover(url: String?): android.graphics.Bitmap? {
        url ?: return null
        return runCatching {
            val req = ImageRequest.Builder(context).data(url).size(Size(COVER_PX, COVER_PX)).allowHardware(false).build()
            SingletonImageLoader.get(context).execute(req).image?.toBitmap()
        }.getOrNull()
    }

    /** The service is going away: the widget keeps the song but shows it paused. Runs from onDestroy, so it does not rely on this scope. */
    fun onServiceStopped() {
        scope.cancel()
        val s = store.load().copy(playing = false)
        store.save(s)
        CoroutineScope(Dispatchers.Default).launch { redraw(context) }
    }

    companion object {
        const val COVER_PX = 512

        suspend fun redraw(context: Context) {
            WidgetBus.refresh(context)
            runCatching { CompactWidget().updateAll(context) }
            runCatching { LargeWidget().updateAll(context) }
        }
    }
}
