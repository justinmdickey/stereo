package dev.dickey.stereo.ui

import dev.dickey.stereo.ui.nowplaying.applyPan
import dev.dickey.stereo.ui.nowplaying.pullsArtBack
import dev.dickey.stereo.ui.nowplaying.settleSubOpen
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LyricsSwipeTest {
    @Test fun upOpensLyricsProportionally() {
        val p = applyPan(0f, 0f, -100f, 400f, true)
        assertEquals(0f, p.sheet, 0f)
        assertEquals(0.25f, p.sub, 1e-6f)
    }

    @Test fun upClampsAtOne() = assertEquals(1f, applyPan(0f, 0.9f, -500f, 400f, true).sub, 0f)

    @Test fun downOnCoverPullsSheet() {
        val p = applyPan(0f, 0f, 80f, 400f, true)
        assertEquals(80f, p.sheet, 0f)
        assertEquals(0f, p.sub, 0f)
    }

    @Test fun downFromLyricsReturnsToCoverThenStopsWhenNotAllowedToClose() {
        val p = applyPan(0f, 0.25f, 300f, 400f, false)
        assertEquals(0f, p.sub, 0f)
        assertEquals(0f, p.sheet, 0f)
    }

    @Test fun downPastCoverCarriesOverToSheetWhenAllowed() {
        val p = applyPan(0f, 0.25f, 300f, 400f, true)
        assertEquals(0f, p.sub, 0f)
        assertEquals(200f, p.sheet, 0.001f)
    }

    @Test fun upUndoesSheetPullFirst() {
        val p = applyPan(50f, 0f, -80f, 400f, true)
        assertEquals(0f, p.sheet, 0f)
        assertEquals(0.075f, p.sub, 1e-6f)
    }

    // Travel of a full change is 400 dp in these cases.
    @Test fun fromMainOpensPast64dpOrFast() {
        assertTrue(settleSubOpen(false, 0.2f, 400f, 0f))      // 80 dp
        assertFalse(settleSubOpen(false, 0.1f, 400f, 0f))     // 40 dp
        assertTrue(settleSubOpen(false, 0.05f, 400f, -450f))  // fast flick up
        assertFalse(settleSubOpen(false, 0.05f, 400f, -350f))
    }

    @Test fun fromSubViewClosesPast96dpOrFast() {
        assertFalse(settleSubOpen(true, 0.7f, 400f, 0f))      // pulled 120 dp
        assertTrue(settleSubOpen(true, 0.8f, 400f, 0f))       // pulled 80 dp: stays
        assertFalse(settleSubOpen(true, 0.99f, 400f, 700f))   // fast flick down
        assertTrue(settleSubOpen(true, 0.99f, 400f, 500f))
    }

    @Test fun momentumNeverPullsArtBack() {
        assertFalse(pullsArtBack(userInput = false, availableY = 800f, subProgress = 1f, startedAtTop = true))
    }

    @Test fun onlyADragThatBeganAtTheTopPullsArtBack() {
        assertTrue(pullsArtBack(true, 20f, 1f, true))
        assertFalse(pullsArtBack(true, 20f, 1f, false))
        assertFalse(pullsArtBack(true, -20f, 1f, true))
        assertFalse(pullsArtBack(true, 20f, 0.5f, true))
    }
}
