package dev.dickey.stereo.playback

import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.Player

/**
 * A skip always ends up playing. Next and Previous (buttons, swipes, the notification, media keys, headset buttons)
 * all reach the session as seekToNext / seekToPrevious, and ExoPlayer keeps the paused state across them. Previous
 * either goes back or restarts the current song depending on the position; both play. Next at the end of the queue
 * does nothing, so it does not start the paused song.
 */
class SkipPlaysPlayer(player: Player) : ForwardingPlayer(player) {
    override fun seekToNext() {
        val had = hasNextMediaItem()
        super.seekToNext()
        if (had) resume()
    }

    override fun seekToNextMediaItem() {
        val had = hasNextMediaItem()
        super.seekToNextMediaItem()
        if (had) resume()
    }

    override fun seekToPrevious() {
        super.seekToPrevious()
        resume()
    }

    override fun seekToPreviousMediaItem() {
        val had = hasPreviousMediaItem()
        super.seekToPreviousMediaItem()
        if (had) resume()
    }

    private fun resume() {
        if (mediaItemCount == 0) return
        if (playbackState == Player.STATE_IDLE) prepare()
        play()
    }
}
