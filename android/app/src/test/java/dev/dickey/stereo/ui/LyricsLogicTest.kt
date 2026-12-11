package dev.dickey.stereo.ui

import dev.dickey.stereo.ui.nowplaying.FollowPause
import dev.dickey.stereo.ui.nowplaying.LYRICS_FOLLOW_PAUSE_MS
import dev.dickey.stereo.ui.nowplaying.lyricsBottomPad
import dev.dickey.stereo.ui.nowplaying.lyricsScrollTarget
import dev.dickey.stereo.ui.nowplaying.lyricsTopPad
import dev.dickey.stereo.ui.nowplaying.pillPointsUp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LyricsLogicTest {
    @Test fun paddingsAddUpToTheViewport() {
        assertEquals(300, lyricsTopPad(1000))
        assertEquals(700, lyricsBottomPad(1000))
        assertEquals(1001, lyricsTopPad(1001) + lyricsBottomPad(1001))
    }

    @Test fun targetPutsTheLineTopAtThirtyPercent() = assertEquals(900, lyricsScrollTarget(1200, 1000, 5000))
    @Test fun targetClampsAtTheTop() = assertEquals(0, lyricsScrollTarget(200, 1000, 5000))
    @Test fun targetClampsAtTheBottom() = assertEquals(5000, lyricsScrollTarget(9000, 1000, 5000))
    @Test fun targetSurvivesAnEmptyRange() = assertEquals(0, lyricsScrollTarget(300, 1000, -4))

    @Test fun pausesForEightSecondsAfterAManualScroll() {
        assertEquals(8_000L, LYRICS_FOLLOW_PAUSE_MS)
        val p = FollowPause().touched(1_000)
        assertTrue(p.paused(1_001))
        assertTrue(p.paused(8_999))
        assertFalse(p.paused(9_000))
        assertEquals(0L, p.remainingMs(20_000))
    }

    @Test fun anotherScrollRestartsThePause() {
        val p = FollowPause().touched(1_000).touched(5_000)
        assertTrue(p.paused(12_999))
        assertFalse(p.paused(13_000))
    }

    @Test fun tappingThePillOrALineEndsThePause() {
        val p = FollowPause().touched(1_000).cleared()
        assertFalse(p.paused(1_001))
    }

    @Test fun followingByDefault() = assertFalse(FollowPause().paused(0))

    @Test fun pillArrowFollowsTheCurrentLine() {
        // anchor is 300 px down a 1000 px list
        assertTrue(pillPointsUp(lineTop = 400, scrollValue = 500, viewportPx = 1000))   // line is at 100 px: above the anchor
        assertFalse(pillPointsUp(lineTop = 900, scrollValue = 500, viewportPx = 1000))  // line is at 400 px: below
    }
}
