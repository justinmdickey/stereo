package dev.dickey.stereo.stats

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

/** The range the Stats page shows. Remembered per device as [key]. */
sealed interface RangeChoice {
    /** What the server's `range` parameter and the bundle's `ranges` map call it ("7d", "2026", "2026-11", "custom"). */
    val param: String
    /** The remembered form: [param], plus the dates for a custom range. */
    val key: String

    /** Week = 7d, Month = 30d, Year = ytd (this calendar year), All time = all. */
    data class Quick(val code: String) : RangeChoice {
        override val param get() = code
        override val key get() = code
    }
    data class Year(val year: Int) : RangeChoice {
        override val param get() = "$year"
        override val key get() = "$year"
    }
    data class Month(val year: Int, val month: Int) : RangeChoice {
        override val param get() = "%04d-%02d".format(year, month)
        override val key get() = param
    }
    data class Custom(val from: LocalDate, val to: LocalDate) : RangeChoice {
        override val param get() = "custom"
        override val key get() = "custom:$from:$to"
    }

    /** True for the ranges picked in the calendar sheet: the calendar chip is accent for these. */
    val picked: Boolean get() = this is Year || this is Month || this is Custom

    companion object {
        val Week = Quick("7d")
        val MonthRange = Quick("30d")
        val YearToDate = Quick("ytd")
        val AllTime = Quick("all")
        /** The default: Month (last 30 days). */
        val Default: RangeChoice = MonthRange
        val quickChips: List<Pair<String, Quick>> = listOf("Week" to Week, "Month" to MonthRange, "Year" to YearToDate, "All time" to AllTime)

        fun parse(key: String?): RangeChoice {
            if (key == null) return Default
            return runCatching {
                when {
                    key in setOf("7d", "30d", "ytd", "all") -> Quick(key)
                    key.startsWith("custom:") -> key.removePrefix("custom:").split(':').let { Custom(LocalDate.parse(it[0]), LocalDate.parse(it[1])) }
                    Regex("""\d{4}""").matches(key) -> Year(key.toInt())
                    Regex("""\d{4}-\d{2}""").matches(key) -> Month(key.take(4).toInt(), key.takeLast(2).toInt()).also { require(it.month in 1..12) }
                    else -> Default
                }
            }.getOrDefault(Default)
        }
    }
}

/** Pure range maths and wording for the Stats page (no Android), so the rules are unit-tested. */
object StatsFormat {
    private val MONTHS_SHORT = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
    private val MONTHS_LONG = listOf("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")
    private val WEEKDAYS = listOf("Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday")

    fun monthShort(m: Int) = MONTHS_SHORT[m - 1]
    fun monthLong(m: Int) = MONTHS_LONG[m - 1]
    fun weekday(d: Int) = WEEKDAYS[d]

    /** "4 h 22 min", "42 min", "5 h", "0 min"; hours get thousands separators. Rounded to the nearest minute. */
    fun duration(ms: Long): String {
        val total = (ms.coerceAtLeast(0) + 30_000) / 60_000
        val h = total / 60
        val m = total % 60
        return when {
            h == 0L -> "$m min"
            m == 0L -> "${grouped(h)} h"
            else -> "${grouped(h)} h $m min"
        }
    }

    fun minutes(min: Int): String = duration(min * 60_000L)

    fun grouped(n: Long): String = "%,d".format(java.util.Locale.US, n)
    fun grouped(n: Int): String = grouped(n.toLong())

    /** "42 plays" / "1 play". */
    fun plays(n: Int): String = if (n == 1) "1 play" else "${grouped(n)} plays"

    /** "Nov 8 to Dec 7, 2026"; across years "Dec 30, 2025 to Jan 5, 2026"; one day "Dec 7, 2026". */
    fun datesLine(from: String, to: String): String {
        val a = runCatching { LocalDate.parse(from) }.getOrNull() ?: return ""
        val b = runCatching { LocalDate.parse(to) }.getOrNull() ?: return ""
        return when {
            a == b -> "${monthShort(a.monthValue)} ${a.dayOfMonth}, ${a.year}"
            a.year == b.year -> "${monthShort(a.monthValue)} ${a.dayOfMonth} to ${monthShort(b.monthValue)} ${b.dayOfMonth}, ${b.year}"
            else -> "${monthShort(a.monthValue)} ${a.dayOfMonth}, ${a.year} to ${monthShort(b.monthValue)} ${b.dayOfMonth}, ${b.year}"
        }
    }

    /** "Dec 5" (or "Dec 5, 2025" when not in [today]'s year). */
    fun dayName(iso: String, today: LocalDate? = null): String {
        val d = runCatching { LocalDate.parse(iso) }.getOrNull() ?: return iso
        return if (today == null || d.year == today.year) "${monthShort(d.monthValue)} ${d.dayOfMonth}" else "${monthShort(d.monthValue)} ${d.dayOfMonth}, ${d.year}"
    }

    /** What the calendar chip says when a picked range is active ("Nov 2026", "2025", "Nov 8 to Dec 7"). */
    fun pickedName(r: RangeChoice): String? = when (r) {
        is RangeChoice.Year -> "${r.year}"
        is RangeChoice.Month -> "${monthShort(r.month)} ${r.year}"
        is RangeChoice.Custom -> "${monthShort(r.from.monthValue)} ${r.from.dayOfMonth} to ${monthShort(r.to.monthValue)} ${r.to.dayOfMonth}"
        is RangeChoice.Quick -> null
    }

    /** The empty-range title: "Nothing from November yet" (the year is added when it is not the current one). */
    fun emptyTitle(r: RangeChoice, today: LocalDate): String = when (r) {
        is RangeChoice.Month -> "Nothing from ${monthLong(r.month)}${if (r.year != today.year) " ${r.year}" else ""} yet"
        is RangeChoice.Year -> "Nothing from ${r.year} yet"
        is RangeChoice.Quick -> when (r.code) {
            "7d" -> "Nothing from the last 7 days yet"
            "30d" -> "Nothing from the last 30 days yet"
            "ytd" -> "Nothing from this year yet"
            else -> "Nothing yet"
        }
        is RangeChoice.Custom -> "Nothing from these dates yet"
    }

    /** Whole days in an inclusive range of ISO dates. */
    fun dayCount(from: String, to: String): Int =
        runCatching { (LocalDate.parse(to).toEpochDay() - LocalDate.parse(from).toEpochDay() + 1).toInt() }.getOrDefault(0)

    /** "+1 h 12 min (+18%) vs previous 30 days", "-42 min (-9%) vs previous 7 days"; null when there is nothing to compare. */
    fun comparison(d: Deltas?, from: String, to: String): String? {
        val ms = d?.ms ?: return null
        val sign = if (ms.change >= 0) "+" else "-"
        val diff = duration(kotlin.math.abs(ms.change))
        val pct = ms.pct?.let { " (${if (it >= 0) "+" else "-"}${kotlin.math.abs(it).let { p -> if (p >= 10) p.toInt().toString() else "%.1f".format(java.util.Locale.US, p) }}%)" }.orEmpty()
        val n = dayCount(from, to)
        return "$sign$diff$pct vs previous ${if (n == 1) "day" else "$n days"}"
    }

    /** "Updated 2 h ago", "Updated just now", "Updated 3 min ago", "Updated 2 d ago". */
    fun updatedAgo(nowSec: Long, generatedAtSec: Long): String {
        val s = (nowSec - generatedAtSec).coerceAtLeast(0)
        return "Updated " + when {
            s < 60 -> "just now"
            s < 3600 -> "${s / 60} min ago"
            s < 86400 -> "${s / 3600} h ago"
            else -> "${s / 86400} d ago"
        }
    }

    /** "New", "Same", "↑ Up 2", "↓ Down 3"; null when there is no previous period to compare with. Never colour alone. */
    fun rankChange(rank: Int?, previousRank: Int?, hasPrevious: Boolean): String? {
        if (!hasPrevious || rank == null) return null
        if (previousRank == null) return "New"
        val d = previousRank - rank
        return when {
            d > 0 -> "↑ Up $d"
            d < 0 -> "↓ Down ${-d}"
            else -> "= Same"
        }
    }

    /** "3 plays not synced yet". */
    fun unsynced(n: Int): String = if (n == 1) "1 play not synced yet" else "$n plays not synced yet"

    /** Genre share as "34%" (under 1% shows "<1%"). */
    fun percent(share: Double): String {
        val p = share * 100
        return if (p in 0.0001..0.999) "<1%" else "${Math.round(p)}%"
    }

    fun hourName(h: Int): String = when (h) { 0 -> "12 am"; in 1..11 -> "$h am"; 12 -> "12 pm"; else -> "${h - 12} pm" }

    /** Year of the pick-list: the years that have data (coverage first day .. today), newest first. */
    fun enabledYears(firstPlayDay: String?, today: LocalDate): List<Int> {
        val first = firstPlayDay?.let { runCatching { LocalDate.parse(it) }.getOrNull() } ?: return emptyList()
        return (today.year downTo first.year).toList()
    }

    /** A month is enabled when it is not before the first play's month and not after today's. */
    fun monthEnabled(year: Int, month: Int, firstPlayDay: String?, today: LocalDate): Boolean {
        val first = firstPlayDay?.let { runCatching { LocalDate.parse(it) }.getOrNull() } ?: return false
        val key = year * 12 + month
        return key >= first.year * 12 + first.monthValue && key <= today.year * 12 + today.monthValue
    }

    /** A finished month: strictly before the current month. */
    fun monthFinished(year: Int, month: Int, today: LocalDate): Boolean = year * 12 + month < today.year * 12 + today.monthValue

    /** The Home card caption "Your 2026 Wrapped is ready", from Dec 1 to Jan 15, when the listing says the year is ready. */
    fun wrappedCaptionYear(today: LocalDate, ready: Boolean): Int? {
        if (!ready) return null
        val inWindow = (today.monthValue == 12) || (today.monthValue == 1 && today.dayOfMonth <= 15)
        if (!inWindow) return null
        return if (today.monthValue == 12) today.year else today.year - 1
    }
}

/** The "3 plays not synced yet" overlay: plays still in the outbox are added to the hero for the ranges that end today. */
object StatsOverlay {
    data class Result(val extraMs: Long, val extraPlays: Int, val unsynced: Int)

    /** Spotify's rule, used only here: 30 s, or the whole track when it is shorter than 30 s. */
    fun counted(msPlayed: Long, durationMs: Long?): Boolean =
        msPlayed >= 30_000 || (durationMs != null && durationMs in 1..29_999 && msPlayed >= durationMs)

    /** True for the ranges the overlay applies to: 7d, 30d, ytd, all, the current month and the current year. */
    fun applies(range: RangeChoice, today: LocalDate): Boolean = when (range) {
        is RangeChoice.Quick -> true
        is RangeChoice.Year -> range.year == today.year
        is RangeChoice.Month -> range.year == today.year && range.month == today.monthValue
        is RangeChoice.Custom -> false
    }

    fun localDay(e: StatsEvent): LocalDate? = runCatching {
        Instant.parse(e.startedAt).plusSeconds(e.tzOffsetMin * 60L).atOffset(ZoneOffset.UTC).toLocalDate()
    }.getOrNull()

    /** Events whose local day falls in the summary's from..to are added; the ranked lists are never re-sorted. */
    fun compute(range: RangeChoice, from: String, to: String, events: List<StatsEvent>, today: LocalDate): Result {
        if (!applies(range, today) || events.isEmpty()) return Result(0, 0, 0)
        val a = runCatching { LocalDate.parse(from) }.getOrNull() ?: return Result(0, 0, 0)
        val b = runCatching { LocalDate.parse(to) }.getOrNull() ?: return Result(0, 0, 0)
        var ms = 0L
        var plays = 0
        for (e in events) {
            val d = localDay(e) ?: continue
            if (d < a || d > b || e.msPlayed < 2_000) continue
            ms += e.msPlayed
            if (counted(e.msPlayed, e.durationMs)) plays++
        }
        return Result(ms, plays, plays)
    }
}
