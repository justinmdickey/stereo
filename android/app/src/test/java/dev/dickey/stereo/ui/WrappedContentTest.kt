package dev.dickey.stereo.ui

import dev.dickey.stereo.stats.Activity
import dev.dickey.stereo.stats.ActivityPoint
import dev.dickey.stereo.stats.RankedItem
import dev.dickey.stereo.stats.WrappedCard
import dev.dickey.stereo.stats.WrappedDeck
import dev.dickey.stereo.ui.stats.activityLabels
import dev.dickey.stereo.ui.wrapped.WrappedContent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WrappedContentTest {
    private val year = WrappedDeck(period = "2026", kind = "year")
    private val month = WrappedDeck(period = "2026-11", kind = "month")

    @Test fun `deck titles`() {
        assertEquals("2026 Wrapped", WrappedContent.title(year))
        assertEquals("November 2026 recap", WrappedContent.title(month))
    }

    @Test fun `minutes card counts up to the minutes and names the biggest month`() {
        val t = WrappedContent.text(WrappedCard(type = "minutes", minutes = 52_340, days = 36.3, plays = 12_000, biggestMonth = "2026-03"), year)
        assertEquals(52_340, t.bigNumber)
        assertEquals("minutes", t.bigLabel)
        assertEquals("That is 36.3 days", t.lines[0].left)
        assertEquals("March", t.lines.last().right)
    }

    @Test fun `short listening is told in hours`() {
        val t = WrappedContent.text(WrappedCard(type = "minutes", minutes = 90, days = 0.1, hours = 1.5, plays = 20), month)
        assertEquals("That is 1.5 hours", t.lines[0].left)
        assertEquals("In November you listened for", t.kicker)
    }

    @Test fun `top songs are numbered with their artist and play count`() {
        val c = WrappedCard(type = "top_songs", songs = listOf(RankedItem(title = "Hey", artist = "Pixies", plays = 1), RankedItem(title = "Two", artist = "B", plays = 40)))
        val t = WrappedContent.text(c, year)
        assertEquals("1. Hey - Pixies", t.lines[0].left)
        assertEquals("1 play", t.lines[0].right)
        assertEquals("40 plays", t.lines[1].right)
    }

    @Test fun `unknown card types still draw something`() {
        assertNull(WrappedContent.text(WrappedCard(type = "mystery_card"), year).bigNumber)
        assertEquals("Mystery card", WrappedContent.text(WrappedCard(type = "mystery_card"), year).kicker)
    }

    @Test fun `seven daily bars get weekday letters`() {
        val a = Activity("day", (1..7).map { ActivityPoint("2026-12-0$it", 10, 3) })
        assertEquals(listOf("T", "W", "T", "F", "S", "S", "M"), activityLabels(a))
    }
}
