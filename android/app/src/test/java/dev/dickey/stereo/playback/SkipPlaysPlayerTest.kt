package dev.dickey.stereo.playback

import androidx.media3.common.Player
import java.lang.reflect.Proxy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SkipPlaysPlayerTest {
    private class Fake(var hasNext: Boolean = true, var hasPrev: Boolean = true, var state: Int = Player.STATE_READY, var items: Int = 3) {
        val calls = mutableListOf<String>()
        val player: Player = Proxy.newProxyInstance(Player::class.java.classLoader, arrayOf(Player::class.java)) { _, m, _ ->
            calls += m.name
            when (m.name) {
                "hasNextMediaItem" -> hasNext
                "hasPreviousMediaItem" -> hasPrev
                "getPlaybackState" -> state
                "getMediaItemCount" -> items
                else -> when (m.returnType) {
                    java.lang.Boolean.TYPE -> false
                    Integer.TYPE -> 0
                    java.lang.Long.TYPE -> 0L
                    else -> null
                }
            }
        } as Player
    }

    @Test fun nextWhilePausedStartsPlayback() {
        val f = Fake()
        SkipPlaysPlayer(f.player).seekToNext()
        assertTrue(f.calls.indexOf("seekToNext") < f.calls.indexOf("play"))
        assertTrue("play" in f.calls)
    }

    @Test fun nextMediaItemAlsoPlays() {
        val f = Fake()
        SkipPlaysPlayer(f.player).seekToNextMediaItem()
        assertTrue("play" in f.calls)
    }

    @Test fun previousAlwaysPlaysWhetherItGoesBackOrRestarts() {
        val f = Fake(hasPrev = false)
        SkipPlaysPlayer(f.player).seekToPrevious()
        assertTrue("seekToPrevious" in f.calls)
        assertTrue("play" in f.calls)
    }

    @Test fun nextAtTheEndOfTheQueueDoesNotStartAPausedSong() {
        val f = Fake(hasNext = false)
        SkipPlaysPlayer(f.player).seekToNext()
        assertFalse("play" in f.calls)
    }

    @Test fun idlePlayerIsPreparedBeforePlaying() {
        val f = Fake(state = Player.STATE_IDLE)
        SkipPlaysPlayer(f.player).seekToNext()
        assertTrue(f.calls.indexOf("prepare") in 0 until f.calls.indexOf("play"))
    }

    @Test fun emptyQueueDoesNothing() {
        val f = Fake(items = 0)
        SkipPlaysPlayer(f.player).seekToPrevious()
        assertEquals(false, "play" in f.calls)
    }
}
