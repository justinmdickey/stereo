package dev.dickey.stereo.playback

import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.common.Timeline
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.cache.CacheWriter
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException

/** One song to fetch: where from, and what it is stored under. */
internal data class BufferTarget(val key: String, val spec: DataSpec)

/**
 * "Buffer ahead": while the player plays, fetches the next few songs of the queue into [QueueBufferCache], one at a
 * time, so playback goes on through a connection drop. The list is recomputed whenever the queue, the shuffle or repeat
 * mode, the quality, the settings or the network change, and the running fetch is dropped as soon as its song is no
 * longer wanted. A song already stored is skipped; one that is a download is never fetched. All Player calls are on the
 * main thread (the service's player listener thread); the fetch itself runs on IO.
 */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@OptIn(ExperimentalCoroutinesApi::class)
class QueuePrefetcher(
    private val scope: CoroutineScope,
    private val player: Player,
    private val policy: StreamPolicy,
    private val prefs: BufferPrefs,
    private val store: QueueBufferCache,
    private val upstream: DataSource.Factory,
    /** True when this network may be used for buffering ([QueueBuffer.networkAllowed]). */
    private val networkAllowed: () -> Boolean,
) : Player.Listener {
    private val plan = MutableStateFlow<List<BufferTarget>>(emptyList())

    fun start() {
        player.addListener(this)
        scope.launch { prefs.version.collect { refresh() } }
        scope.launch { policy.version.collect { refresh() } }
        scope.launch(Dispatchers.IO) { plan.collectLatest { fetchAll(it) } }
        refresh()
    }

    fun stop() { player.removeListener(this) }

    override fun onTimelineChanged(timeline: Timeline, reason: Int) = refresh()
    override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) = refresh()
    override fun onShuffleModeEnabledChanged(shuffleModeEnabled: Boolean) = refresh()
    override fun onRepeatModeChanged(repeatMode: Int) = refresh()
    override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) = refresh()

    /** Call when the network changes (a connection came back, or Wi-Fi was left). */
    fun onNetworkChanged() = refresh()

    /** Recomputes what should be buffered. Cheap; safe to call often. */
    fun refresh() {
        plan.value = targets()
    }

    private fun targets(): List<BufferTarget> {
        val count = prefs.count
        if (count <= 0 || !player.playWhenReady || !networkAllowed()) return emptyList()
        val timeline = player.currentTimeline
        if (timeline.isEmpty) return emptyList()
        val current = player.currentMediaItemIndex
        val windows = QueueBuffer.upcoming(current, count) { i ->
            val n = timeline.getNextWindowIndex(i, player.repeatMode, player.shuffleModeEnabled)
            if (n == C.INDEX_UNSET) -1 else n
        }
        val quality = policy.current()
        val window = Timeline.Window()
        return windows.mapNotNull { w ->
            val item = timeline.getWindow(w, window).mediaItem
            val uri = item.localConfiguration?.uri?.toString() ?: return@mapNotNull null
            if (!uri.startsWith("http") || !StreamUrls.isStreamUrl(uri)) return@mapNotNull null // downloads (file://) and DJ clips
            val r = StreamUrls.resolve(uri, quality)
            val key = r.cacheKey ?: return@mapNotNull null
            BufferTarget(key, DataSpec.Builder().setUri(android.net.Uri.parse(r.url)).setKey(key).build())
        }
    }

    private suspend fun fetchAll(list: List<BufferTarget>) {
        for (t in list) {
            if (!currentCoroutineContext().isActive) return
            if (store.isComplete(t.key)) continue
            if (!fetch(t)) return // offline or server trouble: the next network/queue event tries again
        }
    }

    /** Fetches one song through the cache. False when it failed (nothing is retried in a loop). */
    private suspend fun fetch(t: BufferTarget): Boolean = withContext(Dispatchers.IO) {
        // A transcoded stream cannot be continued from a half copy: start it over.
        if (QueueBuffer.isTranscodedKey(t.key)) store.discard(t.key)
        val source = store.writer(upstream)
        var writer: CacheWriter? = null
        val job = coroutineContext[kotlinx.coroutines.Job]
        writer = CacheWriter(source, t.spec, ByteArray(64 * 1024)) { _, _, _ -> if (job?.isActive == false) writer?.cancel() }
        try {
            writer.cache()
            true
        } catch (e: IOException) {
            if (QueueBuffer.isTranscodedKey(t.key)) store.discard(t.key)
            false
        } catch (e: InterruptedException) {
            false
        } catch (e: RuntimeException) {
            false
        }
    }
}
