package dev.dickey.stereo.ui.wrapped

import dev.dickey.stereo.stats.StatsFormat
import dev.dickey.stereo.stats.WrappedCard
import dev.dickey.stereo.stats.WrappedDeck

/** One row of text on a card: a name and an optional figure on the right. */
data class WLine(val left: String, val right: String? = null)

/**
 * What a card says, as plain data. The on-screen card and the 1080x1920 share image are both drawn from this, so
 * they can never disagree. [bigNumber] counts up on screen (unless reduce-motion); [big] is a fixed headline.
 */
data class WText(
    val kicker: String,
    val bigNumber: Int? = null,
    val big: String? = null,
    val bigLabel: String? = null,
    val lines: List<WLine> = emptyList(),
    val footer: String? = null,
)

object WrappedContent {
    /** "2026-03" -> "March"; anything else comes back as it is. */
    fun monthName(ym: String?): String = ym?.let { runCatching { StatsFormat.monthLong(it.substring(5, 7).toInt()) }.getOrDefault(it) }.orEmpty()

    /** "March 2026" for a monthly deck's title. */
    fun monthTitle(ym: String): String = runCatching { "${StatsFormat.monthLong(ym.substring(5, 7).toInt())} ${ym.take(4)}" }.getOrDefault(ym)

    fun title(deck: WrappedDeck): String = if (deck.kind == "month" || deck.period.length > 4) "${monthTitle(deck.period)} recap" else "${deck.period} Wrapped"

    private fun hoursText(h: Double): String = if (h >= 10) "${Math.round(h)} hours" else "%.1f hours".format(java.util.Locale.US, h).replace(".0 ", " ")

    fun text(card: WrappedCard, deck: WrappedDeck): WText {
        val monthly = deck.kind == "month" || deck.period.length > 4
        return when (card.type) {
            "opening" -> WText("Stereo", big = "${card.year ?: deck.period}", bigLabel = "Wrapped", footer = "Your year in music")
            "minutes" -> WText(
                if (monthly) "In ${monthName(deck.period)} you listened for" else "This year you listened for",
                bigNumber = card.minutes, bigLabel = "minutes",
                lines = listOfNotNull(
                    if (card.days >= 1.0) WLine("That is ${"%.1f".format(java.util.Locale.US, card.days).removeSuffix(".0")} days") else WLine("That is ${hoursText(card.hours)}"),
                    WLine(StatsFormat.plays(card.plays)),
                    card.biggestMonth?.let { WLine("Biggest month", monthName(it)) },
                ),
            )
            "top_artist" -> {
                val a = card.artist
                WText(
                    "Your top artist", big = a?.label.orEmpty(), bigLabel = a?.let { StatsFormat.plays(it.plays) },
                    lines = listOfNotNull(
                        WLine("${hoursText(card.hours)} together"),
                        card.numberOneMonths?.takeIf { it > 0 }?.let { WLine("Number one in $it of ${card.monthsInYear ?: 12} months") },
                    ) + card.next.mapIndexed { i, n -> WLine("${i + 2}. ${n.label}", StatsFormat.plays(n.plays)) },
                )
            }
            "top_artists" -> WText("Your top artists", lines = card.artists.mapIndexed { i, n -> WLine("${i + 1}. ${n.label}", StatsFormat.plays(n.plays)) })
            "top_songs" -> WText(
                "Your top songs",
                lines = card.songs.mapIndexed { i, s -> WLine("${i + 1}. ${s.label}${s.artist?.let { " - $it" }.orEmpty()}", StatsFormat.plays(s.plays)) },
                footer = card.numberOneBestMonth?.let { "Number one song peaked in ${monthName(it.month)}" },
            )
            "top_albums" -> WText("Your top albums", lines = card.albums.mapIndexed { i, s -> WLine("${i + 1}. ${s.label}${s.artist?.let { " - $it" }.orEmpty()}", StatsFormat.plays(s.plays)) })
            "genres_decades" -> WText(
                "Your sound",
                lines = card.genres.mapIndexed { i, g -> WLine("${i + 1}. ${g.name}", StatsFormat.percent(g.share)) } +
                    listOfNotNull(card.topYear?.let { WLine("Most played year", "$it") }),
                footer = card.decades.maxByOrNull { it.plays }?.let { "Mostly music from the ${it.decade}s" },
            )
            "clock" -> WText(
                "When you listen",
                big = card.busiestHour?.let { StatsFormat.hourName(it) }, bigLabel = "your busiest hour",
                lines = listOfNotNull(
                    card.busiestWeekday?.let { WLine("Busiest day", StatsFormat.weekday(it)) },
                    card.read?.takeIf { it.isNotBlank() }?.let { WLine(it.replaceFirstChar { c -> c.uppercase() }) },
                    card.latestNight?.let { WLine("Latest night", "${it.time}, ${StatsFormat.dayName(it.day)}") },
                ),
            )
            "streaks_records" -> WText(
                "Streaks and records",
                bigNumber = card.longestStreak?.days?.takeIf { it > 1 }, bigLabel = card.longestStreak?.days?.takeIf { it > 1 }?.let { "days in a row" },
                lines = listOfNotNull(
                    card.biggestDay?.let { WLine("Biggest day", "${StatsFormat.minutes(it.minutes)}, ${StatsFormat.dayName(it.day)}") },
                    card.mostPlaysDay?.let { WLine("Most plays in a day", "${it.plays}, ${StatsFormat.dayName(it.day)}") },
                    card.mostReplayed?.let { WLine("Most replayed in a day", "${it.title.orEmpty()} x${it.plays}") },
                ),
            )
            "discoveries" -> WText(
                "Discoveries",
                bigNumber = card.newArtists?.takeIf { it > 0 }, bigLabel = card.newArtists?.takeIf { it > 0 }?.let { if (it == 1) "new artist" else "new artists" },
                lines = listOfNotNull(
                    card.stuck?.let { WLine("The one that stuck", it.name) },
                    card.firstPlay?.let { WLine("First played", StatsFormat.dayName(it)) },
                    card.comeback?.let { WLine("Comeback", "${it.name}, ${StatsFormat.plays(it.plays)}") },
                ),
            )
            "how_you_listen" -> WText(
                "How you listen",
                big = card.skips?.let { StatsFormat.percent(it.finishedShare) }, bigLabel = card.skips?.let { "of songs finished" },
                lines = listOfNotNull(
                    card.listen?.let { WLine("On shuffle", StatsFormat.percent(it.shuffleShare)) },
                    card.listen?.let { WLine("Offline", StatsFormat.percent(it.offlineShare)) },
                    card.listen?.context?.firstOrNull()?.let { WLine("Mostly from", it.name) },
                ),
            )
            "summary" -> WText(
                if (monthly) "${monthTitle(deck.period)} recap" else "${card.year ?: deck.period} Wrapped",
                bigNumber = card.minutes, bigLabel = "minutes",
                lines = card.topArtists.take(5).mapIndexed { i, a -> WLine("${i + 1}. ${a.label}") } +
                    card.topSongs.take(5).mapIndexed { i, s -> WLine("${i + 1}. ${s.label}", s.artist) },
                footer = listOfNotNull(card.topAlbum?.let { "Top album: ${it.label}" }, card.topGenre?.let { "Top genre: $it" }).joinToString("  ").ifBlank { null },
            )
            else -> WText(card.type.replace('_', ' ').replaceFirstChar { it.uppercase() })
        }
    }
}
