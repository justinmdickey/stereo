package dev.dickey.stereo.stats

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate

class StatsFormatTest {
    private val today = LocalDate.of(2026, 12, 7)

    @Test fun `durations read as h and min`() {
        assertEquals("4 h 22 min", StatsFormat.duration((4 * 60 + 22) * 60_000L))
        assertEquals("42 min", StatsFormat.duration(42 * 60_000L))
        assertEquals("0 min", StatsFormat.duration(0))
        assertEquals("0 min", StatsFormat.duration(20_000))
        assertEquals("1 min", StatsFormat.duration(40_000))
        assertEquals("5 h", StatsFormat.duration(5 * 3_600_000L))
        assertEquals("1 h 1 min", StatsFormat.duration(61 * 60_000L))
        assertEquals("1,204 h 5 min", StatsFormat.duration((1204 * 60 + 5) * 60_000L))
        assertEquals("1 play", StatsFormat.plays(1))
        assertEquals("1,234 plays", StatsFormat.plays(1234))
    }

    @Test fun `dates line and picked names`() {
        assertEquals("Nov 8 to Dec 7, 2026", StatsFormat.datesLine("2026-11-08", "2026-12-07"))
        assertEquals("Dec 30, 2025 to Jan 5, 2026", StatsFormat.datesLine("2025-12-30", "2026-01-05"))
        assertEquals("Dec 7, 2026", StatsFormat.datesLine("2026-12-07", "2026-12-07"))
        assertEquals("Nov 2026", StatsFormat.pickedName(RangeChoice.Month(2026, 11)))
        assertEquals("2025", StatsFormat.pickedName(RangeChoice.Year(2025)))
        assertEquals("Nov 8 to Dec 7", StatsFormat.pickedName(RangeChoice.Custom(LocalDate.of(2026, 11, 8), LocalDate.of(2026, 12, 7))))
        assertNull(StatsFormat.pickedName(RangeChoice.Week))
        assertFalse(RangeChoice.Week.picked)
        assertTrue(RangeChoice.Month(2026, 11).picked)
    }

    @Test fun `range keys round trip and the default is Month`() {
        assertEquals(RangeChoice.Quick("30d"), RangeChoice.Default)
        for (r in listOf(RangeChoice.Week, RangeChoice.YearToDate, RangeChoice.AllTime, RangeChoice.Year(2025), RangeChoice.Month(2026, 11), RangeChoice.Custom(LocalDate.of(2026, 1, 2), LocalDate.of(2026, 3, 4)))) {
            assertEquals(r, RangeChoice.parse(r.key))
        }
        assertEquals(RangeChoice.Default, RangeChoice.parse("garbage"))
        assertEquals(RangeChoice.Default, RangeChoice.parse("2026-13"))
        assertEquals(RangeChoice.Default, RangeChoice.parse(null))
        assertEquals("2026-11", RangeChoice.Month(2026, 11).param)
        assertEquals("custom", RangeChoice.Custom(today, today).param)
        assertEquals(listOf("7d", "30d", "ytd", "all"), RangeChoice.quickChips.map { it.second.param })
    }

    @Test fun `years and months before the first play or after today are disabled`() {
        val first = "2026-12-05"
        assertEquals(listOf(2026), StatsFormat.enabledYears(first, today))
        assertEquals(listOf(2026, 2025, 2024), StatsFormat.enabledYears("2024-03-01", today))
        assertTrue(StatsFormat.enabledYears(null, today).isEmpty())
        assertTrue(StatsFormat.monthEnabled(2026, 12, first, today))
        assertFalse(StatsFormat.monthEnabled(2026, 11, first, today))
        assertFalse(StatsFormat.monthEnabled(2027, 1, first, today))
        assertTrue(StatsFormat.monthEnabled(2026, 3, "2024-03-01", today))
        assertFalse(StatsFormat.monthEnabled(2024, 2, "2024-03-01", today))
        assertFalse(StatsFormat.monthEnabled(2026, 12, null, today))
    }

    @Test fun `previous period wording`() {
        val up = Deltas(ms = Delta(previous = 3_600_000, change = 72 * 60_000L, pct = 120.0))
        assertEquals("+1 h 12 min (+120%) vs previous 30 days", StatsFormat.comparison(up, "2026-11-08", "2026-12-07"))
        val down = Deltas(ms = Delta(previous = 100, change = -42 * 60_000L, pct = -9.4))
        assertEquals("-42 min (-9.4%) vs previous 7 days", StatsFormat.comparison(down, "2026-12-01", "2026-12-07"))
        assertEquals("+2 min vs previous 31 days", StatsFormat.comparison(Deltas(ms = Delta(change = 120_000)), "2026-12-01", "2026-12-31"))
        assertNull(StatsFormat.comparison(null, "2026-12-01", "2026-12-07"))
        assertEquals(30, StatsFormat.dayCount("2026-11-08", "2026-12-07"))
    }

    @Test fun `updated ago and rank change words`() {
        assertEquals("Updated just now", StatsFormat.updatedAgo(1000, 990))
        assertEquals("Updated 5 min ago", StatsFormat.updatedAgo(1300, 1000))
        assertEquals("Updated 2 h ago", StatsFormat.updatedAgo(10_000, 2_500))
        assertEquals("Updated 3 d ago", StatsFormat.updatedAgo(300_000, 0))
        assertEquals("New", StatsFormat.rankChange(1, null, true))
        assertNull(StatsFormat.rankChange(1, null, false))
        assertEquals("= Same", StatsFormat.rankChange(3, 3, true))
        assertEquals("↑ Up 2", StatsFormat.rankChange(1, 3, true))
        assertEquals("↓ Down 3", StatsFormat.rankChange(5, 2, true))
        assertEquals("3 plays not synced yet", StatsFormat.unsynced(3))
        assertEquals("<1%", StatsFormat.percent(0.004))
        assertEquals("34%", StatsFormat.percent(0.3412))
    }

    @Test fun `empty range title and finished months`() {
        assertEquals("Nothing from November yet", StatsFormat.emptyTitle(RangeChoice.Month(2026, 11), today))
        assertEquals("Nothing from November 2025 yet", StatsFormat.emptyTitle(RangeChoice.Month(2025, 11), today))
        assertTrue(StatsFormat.monthFinished(2026, 11, today))
        assertFalse(StatsFormat.monthFinished(2026, 12, today))
        assertTrue(StatsFormat.monthFinished(2025, 12, today))
    }

    @Test fun `wrapped caption shows Dec 1 to Jan 15 only while ready`() {
        assertEquals(2026, StatsFormat.wrappedCaptionYear(LocalDate.of(2026, 12, 1), true))
        assertEquals(2026, StatsFormat.wrappedCaptionYear(LocalDate.of(2027, 1, 15), true))
        assertNull(StatsFormat.wrappedCaptionYear(LocalDate.of(2027, 1, 16), true))
        assertNull(StatsFormat.wrappedCaptionYear(LocalDate.of(2026, 11, 30), true))
        assertNull(StatsFormat.wrappedCaptionYear(LocalDate.of(2026, 12, 7), false))
    }

    // ---- overlay ----

    private fun ev(start: String, tz: Int, ms: Long, dur: Long? = 200_000) =
        StatsEvent(id = start, trackId = "t", startedAt = start, tzOffsetMin = tz, msPlayed = ms, durationMs = dur)

    @Test fun `counted follows the 30 second rule and the short track rule`() {
        assertTrue(StatsOverlay.counted(30_000, 200_000))
        assertFalse(StatsOverlay.counted(29_999, 200_000))
        assertTrue(StatsOverlay.counted(20_000, 20_000)) // a 20 s track played whole
        assertFalse(StatsOverlay.counted(15_000, 20_000))
        assertFalse(StatsOverlay.counted(5_000, null))
    }

    @Test fun `overlay adds minutes for every listen and plays only for counted ones, in range`() {
        val events = listOf(
            ev("2026-12-07T10:00:00Z", 0, 200_000), // counted
            ev("2026-12-07T10:10:00Z", 0, 10_000), // skip: time, no play
            ev("2026-12-07T23:30:00Z", 120, 60_000), // local day Dec 8: outside a range ending Dec 7
            ev("2026-11-01T10:00:00Z", 0, 60_000), // before the range
            ev("2026-12-07T09:00:00Z", 0, 1_500), // under 2 s: nothing
        )
        val r = StatsOverlay.compute(RangeChoice.Month(2026, 12), "2026-12-01", "2026-12-07", events, today)
        assertEquals(210_000, r.extraMs)
        assertEquals(1, r.extraPlays)
        assertEquals(1, r.unsynced)
    }

    @Test fun `overlay uses the event's own offset for its local day`() {
        // 23:30 UTC at +02:00 is Dec 8 local: inside a range that ends Dec 8, outside one that ends Dec 7.
        val e = listOf(ev("2026-12-07T23:30:00Z", 120, 60_000))
        assertEquals(1, StatsOverlay.compute(RangeChoice.Week, "2026-12-02", "2026-12-08", e, today).unsynced)
        assertEquals(0, StatsOverlay.compute(RangeChoice.Week, "2026-12-01", "2026-12-07", e, today).unsynced)
        // 00:30 UTC at -05:00 is the evening before
        val w = listOf(ev("2026-12-08T00:30:00Z", -300, 60_000))
        assertEquals(1, StatsOverlay.compute(RangeChoice.Week, "2026-12-01", "2026-12-07", w, today).unsynced)
    }

    @Test fun `overlay applies to 7d 30d ytd all, this month and this year only`() {
        assertTrue(StatsOverlay.applies(RangeChoice.Week, today))
        assertTrue(StatsOverlay.applies(RangeChoice.AllTime, today))
        assertTrue(StatsOverlay.applies(RangeChoice.Year(2026), today))
        assertTrue(StatsOverlay.applies(RangeChoice.Month(2026, 12), today))
        assertFalse(StatsOverlay.applies(RangeChoice.Month(2026, 11), today))
        assertFalse(StatsOverlay.applies(RangeChoice.Year(2025), today))
        assertFalse(StatsOverlay.applies(RangeChoice.Custom(today, today), today))
        val e = listOf(ev("2026-12-07T10:00:00Z", 0, 200_000))
        assertEquals(0, StatsOverlay.compute(RangeChoice.Custom(today, today), "2026-12-07", "2026-12-07", e, today).unsynced)
    }
}
