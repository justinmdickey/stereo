package dev.dickey.stereo.playback

import android.os.SystemClock
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.ShuffleOrder.DefaultShuffleOrder

/**
 * Makes seeking work in a transcoded stream. Navidrome's transcoded response has no length and ignores Range, so
 * ExoPlayer sees an unseekable stream of unknown duration and the lock screen, notification and seek bar cannot
 * seek in it. For those items this player reports the song's known duration, says seeking is allowed, and turns a
 * seek into "reload this item with `timeOffset=<seconds>`", reporting positions shifted by that offset. Everything
 * else (raw streams, downloaded files, DJ clips) passes straight through to ExoPlayer.
 *
 * The offset travels in the item's URL fragment (see [StreamUrls]), so there is no state to keep in step: the
 * reloaded item is the same queue slot with the same media id and metadata.
 */
class TranscodeSeekPlayer(private val exo: ExoPlayer, private val policy: StreamPolicy) : ForwardingPlayer(exo) {
    @Volatile private var reloadedAt = 0L

    /** True if the item the service just reloaded for a seek is what a PLAYLIST_CHANGED transition is about. */
    fun consumeReload(): Boolean {
        val recent = SystemClock.elapsedRealtime() - reloadedAt < 1_500
        reloadedAt = 0
        return recent
    }

    private fun transcoded(): Boolean = policy.openedAs(exo.currentMediaItem?.mediaId)?.transcoded == true

    private fun offsetMs(): Long =
        if (!transcoded()) 0L else (exo.currentMediaItem?.localConfiguration?.uri?.toString()?.let { StreamUrls.offsetSeconds(it) } ?: 0) * 1000L

    private fun knownDurationMs(): Long = exo.mediaMetadata.durationMs ?: C.TIME_UNSET

    override fun getCurrentPosition(): Long = super.getCurrentPosition() + offsetMs()
    override fun getContentPosition(): Long = super.getContentPosition() + offsetMs()
    override fun getBufferedPosition(): Long = super.getBufferedPosition() + offsetMs()
    override fun getContentBufferedPosition(): Long = super.getContentBufferedPosition() + offsetMs()

    override fun getDuration(): Long = if (transcoded()) knownDurationMs().takeIf { it != C.TIME_UNSET } ?: super.getDuration() else super.getDuration()
    override fun getContentDuration(): Long = duration

    override fun isCurrentMediaItemSeekable(): Boolean = (transcoded() && knownDurationMs() != C.TIME_UNSET) || super.isCurrentMediaItemSeekable()

    override fun getAvailableCommands(): Player.Commands {
        val base = super.getAvailableCommands()
        return if (isCurrentMediaItemSeekable() && !base.contains(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM)) {
            base.buildUpon().add(Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM).build()
        } else base
    }

    override fun isCommandAvailable(command: Int): Boolean = availableCommands.contains(command)

    override fun seekTo(positionMs: Long) {
        if (transcoded()) reload(positionMs) else super.seekTo(positionMs)
    }

    override fun seekTo(mediaItemIndex: Int, positionMs: Long) {
        if (transcoded() && mediaItemIndex == exo.currentMediaItemIndex) reload(positionMs) else super.seekTo(mediaItemIndex, positionMs)
    }

    override fun seekToPrevious() {
        // ExoPlayer judges "past the first few seconds" from its own (offset-less) position; use the real one.
        if (transcoded() && currentPosition > exo.maxSeekToPreviousPosition) reload(0) else super.seekToPrevious()
    }

    /** Swaps the current item for the same song asked to start at [positionMs] (whole seconds, as Navidrome takes them). */
    private fun reload(positionMs: Long) {
        val item = exo.currentMediaItem ?: return
        val uri = item.localConfiguration?.uri?.toString() ?: return
        val dur = knownDurationMs()
        val pos = if (dur != C.TIME_UNSET) positionMs.coerceIn(0, (dur - 1_000).coerceAtLeast(0)) else positionMs.coerceAtLeast(0)
        val index = exo.currentMediaItemIndex
        val order = if (exo.shuffleModeEnabled) shuffleOrder() else null
        reloadedAt = SystemClock.elapsedRealtime()
        exo.replaceMediaItem(index, item.buildUpon().setUri(StreamUrls.withOffset(uri, (pos / 1000).toInt())).build())
        // Replacing a window re-inserts it at a random place in the shuffle order; put the order back as it was.
        if (order != null && order.size == exo.currentTimeline.windowCount) exo.setShuffleOrder(DefaultShuffleOrder(order, System.nanoTime()))
    }

    private fun shuffleOrder(): IntArray? {
        val timeline = exo.currentTimeline
        if (timeline.isEmpty) return null
        val out = ArrayList<Int>()
        var i = timeline.getFirstWindowIndex(true)
        while (i != C.INDEX_UNSET) { out.add(i); i = timeline.getNextWindowIndex(i, Player.REPEAT_MODE_OFF, true) }
        return out.toIntArray()
    }
}
