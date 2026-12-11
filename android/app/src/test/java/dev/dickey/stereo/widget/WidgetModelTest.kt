package dev.dickey.stereo.widget

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WidgetModelTest {
    private val song = WidgetSnapshot("42", "Golden Hour", "JVKE", playing = true)

    @Test fun playingSongShowsPauseButton() {
        val m = WidgetModel.from(song)
        assertEquals("Golden Hour", m.title)
        assertEquals("JVKE", m.subtitle)
        assertTrue(m.showPause)
        assertEquals("Pause", m.playDescription)
    }

    @Test fun pausedSongShowsPlayButton() {
        val m = WidgetModel.from(song.copy(playing = false))
        assertFalse(m.showPause)
        assertEquals("Play", m.playDescription)
        assertTrue(m.hasSong)
    }

    @Test fun nothingLoadedPromptsToResume() {
        val m = WidgetModel.from(WidgetSnapshot())
        assertEquals(WidgetModel.EMPTY_TITLE, m.title)
        assertEquals(WidgetModel.EMPTY_SUBTITLE, m.subtitle)
        assertFalse(m.hasSong)
        assertFalse(m.showPause)
    }

    @Test fun idWithoutTitleCountsAsEmpty() {
        assertFalse(WidgetModel.from(WidgetSnapshot("1", "", "x", true)).hasSong)
    }

    @Test fun blankArtistFallsBack() {
        assertEquals("Unknown artist", WidgetModel.from(song.copy(artist = " ")).subtitle)
    }

    @Test fun onlyRealChangesRedraw() {
        assertTrue(WidgetDiff.needsUpdate(null, song))
        assertFalse(WidgetDiff.needsUpdate(song, song.copy()))
        assertTrue(WidgetDiff.needsUpdate(song, song.copy(playing = false)))
        assertTrue(WidgetDiff.needsUpdate(song, song.copy(mediaId = "43", title = "Next")))
    }

    @Test fun emptyPlayerEventKeepsTheShownSongPaused() {
        val kept = WidgetDiff.accept(song, WidgetSnapshot())
        assertEquals(song.copy(playing = false), kept)
    }

    @Test fun realSongReplacesStoredOne() {
        val next = WidgetSnapshot("43", "Paper 4", "X", playing = true)
        assertEquals(next, WidgetDiff.accept(song, next))
        assertEquals(WidgetSnapshot(), WidgetDiff.accept(null, WidgetSnapshot()))
    }

    @Test fun failedCoverFetchNeverSaves() {
        assertFalse(WidgetCover.shouldSave(false))
        assertTrue(WidgetCover.shouldSave(true))
    }

    @Test fun coverIsFetchedOnlyForAnotherSongAndDrawnOnlyForItsOwn() {
        assertTrue(WidgetCover.shouldFetch("41", "42"))
        assertTrue(WidgetCover.shouldFetch(null, "42"))
        assertFalse(WidgetCover.shouldFetch("42", "42"))
        assertFalse(WidgetCover.shouldFetch("42", null))
        assertTrue(WidgetCover.shouldDraw("42", "42"))
        assertFalse(WidgetCover.shouldDraw("41", "42"))
        assertFalse(WidgetCover.shouldDraw("42", null))
    }
}
