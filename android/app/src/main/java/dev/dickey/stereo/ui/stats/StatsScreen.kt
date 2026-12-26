package dev.dickey.stereo.ui.stats

import dev.dickey.stereo.ui.components.LineButton
import dev.dickey.stereo.ui.components.groupRowIn
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.background
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.stats.Coverage
import dev.dickey.stereo.stats.RangeChoice
import dev.dickey.stereo.stats.StatsFormat
import dev.dickey.stereo.stats.Summary
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

/** Where the Stats page can go. Ids are Navidrome ids. */
class StatsNav(
    val onBack: () -> Unit,
    val onSeeAll: (kind: String) -> Unit,
    val onArtist: (String) -> Unit,
    val onAlbum: (String) -> Unit,
    val onGenre: (String) -> Unit,
    val onWrapped: (period: String) -> Unit,
    val onItem: (kind: String, ident: String) -> Unit,
)

/** The Stats page: opens from Home. See docs/design.md "Stats and Wrapped (shared)". */
@Composable
fun StatsScreen(nav: StatsNav) {
    val container = LocalContainer.current
    val stats = currentStats()
    val vm = viewModel<StatsViewModel>(key = "stats:${container.accountKey()}:${stats.api.ownOnly}") { StatsViewModel(container, stats) }
    val ui by vm.ui.collectAsState()
    var sheet by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize()) {
        StereoIconButton(StereoIcons.Back, "Back", nav.onBack, Modifier.padding(start = 8.dp, top = 4.dp))
        when (ui.phase) {
            StatsUi.Phase.Loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = AccentText) }
            StatsUi.Phase.NeedsConnection -> Column(
                Modifier.fillMaxSize().padding(24.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text("Stats need a connection the first time.", color = TextSecondary, textAlign = TextAlign.Center)
                LineButton("Try again", vm::retry)
            }
            StatsUi.Phase.Ready -> StatsPage(ui, vm, nav, onPicker = { sheet = true })
        }
    }
    if (sheet) RangeSheet(ui, onDismiss = { sheet = false }, onPick = { vm.selectRange(it); sheet = false })
}

@Composable
private fun StatsPage(ui: StatsUi, vm: StatsViewModel, nav: StatsNav, onPicker: () -> Unit) {
    val s = ui.summary
    val noPlays = s != null && s.historyStarts == null && ui.coverage?.firstPlayDay == null
    val wrappedYear = ui.wrapped?.years?.firstOrNull { it.current && it.ready }?.year
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 24.dp)) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Stats", Modifier.weight(1f), fontSize = 30.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
                if (wrappedYear != null && !(s?.early ?: false) && !noPlays) {
                    Box(
                        Modifier.clip(RoundedCornerShape(17.dp)).background(Accent).clickable(onClickLabel = "Open $wrappedYear Wrapped") { nav.onWrapped("$wrappedYear") }
                            .padding(horizontal = 14.dp, vertical = 8.dp),
                    ) { Text("$wrappedYear Wrapped", fontSize = 13.sp, fontWeight = FontWeight.Bold, color = OnAccent) }
                }
            }
        }
        if (noPlays) {
            item { Text("Play something and your stats start here.", Modifier.padding(top = 12.dp), color = TextSecondary, fontSize = 15.sp) }
            return@LazyColumn
        }
        item { RangeRow(ui, vm::selectRange, onPicker) }
        item { DatesBlock(ui) }
        if (s == null) {
            item {
                if (ui.rangeNeedsConnection) {
                    val custom = ui.range is RangeChoice.Custom
                    NoteCard(Modifier.padding(top = 16.dp)) {
                        Text(if (custom) "Custom dates need a connection" else "This range needs a connection", color = TextPrimary, fontSize = 15.sp)
                        LineButton("Try again", vm::retry)
                    }
                } else Box(Modifier.fillMaxWidth().padding(top = 40.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = AccentText) }
            }
            return@LazyColumn
        }
        if (s.empty) { emptyRange(ui, s, vm, nav); return@LazyColumn }
        statsSections(ui, s, vm, nav)
    }
}

@Composable
private fun RangeRow(ui: StatsUi, onSelect: (RangeChoice) -> Unit, onPicker: () -> Unit) {
    LazyRow(Modifier.padding(top = 14.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        RangeChoice.quickChips.forEach { (label, r) ->
            item(key = label) { Chip(label, selected = ui.range == r, onClick = { onSelect(r) }) }
        }
        item(key = "calendar") {
            val picked = ui.range.picked
            Chip(StatsFormat.pickedName(ui.range) ?: "Dates", selected = picked, onClick = onPicker, description = "Pick a month, year or dates")
        }
    }
}

@Composable
private fun DatesBlock(ui: StatsUi) {
    val s = ui.summary
    Column(Modifier.padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        if (s != null && s.from.isNotEmpty()) Text(StatsFormat.datesLine(s.from, s.to), fontSize = 14.sp, color = TextSecondary)
        val parts = mutableListOf<String>()
        if (ui.updatedAtSec > 0) parts += StatsFormat.updatedAgo(System.currentTimeMillis() / 1000, ui.updatedAtSec) + if (ui.offline) " · offline" else ""
        else if (ui.offline) parts += "Offline"
        if (ui.overlay.unsynced > 0) parts += StatsFormat.unsynced(ui.overlay.unsynced)
        if (parts.isNotEmpty()) Text(parts.joinToString("   "), fontSize = 13.sp, color = TextMuted)
    }
}

private fun androidx.compose.foundation.lazy.LazyListScope.statsSections(ui: StatsUi, s: Summary, vm: StatsViewModel, nav: StatsNav) {
    val plays = s.totals.plays + ui.overlay.extraPlays
    val ms = s.totals.ms + ui.overlay.extraMs
    val early = s.early
    item { Hero(ms, plays, s, early, ui) }
    if (!early) item { MonthlyRecap(ui, s, nav) }
    if (early) item { EarlyNote(ui, s) }
    if (s.activity.series.isNotEmpty()) {
        item { SectionHeader("Activity") }
        item { ActivityChart(s.activity) }
    }
    if (s.topArtists.isNotEmpty()) {
        item { SectionHeader("Top artists") { nav.onSeeAll("artists") } }
        topRows("artists", s.topArtists, nav, ui.range)
    }
    if (s.topSongs.isNotEmpty()) {
        item { SectionHeader("Top songs") { nav.onSeeAll("songs") } }
        topRows("songs", s.topSongs, nav, ui.range)
    }
    if (s.topAlbums.isNotEmpty()) {
        item { SectionHeader("Top albums") { nav.onSeeAll("albums") } }
        topRows("albums", s.topAlbums, nav, ui.range)
    }
    if (s.topGenres.isNotEmpty()) {
        item { SectionHeader("Top genres") { nav.onSeeAll("genres") } }
        item { GenreBars(s.topGenres) }
    }
    if (early) {
        item { Caption("Streaks, trends and Wrapped appear once there is a week of listening.", Modifier.padding(top = 28.dp)) }
    } else {
        if (s.clock.busiestHour != null) {
            item { SectionHeader("Listening clock") }
            item { ClockGrid(s.clock) }
            item {
                val h = StatsFormat.hourName(s.clock.busiestHour!!)
                val d = s.clock.busiestWeekday?.let { StatsFormat.weekday(it) }
                Caption("Busiest hour $h" + (d?.let { ", busiest day $it" } ?: ""), Modifier.padding(top = 8.dp), color = TextSecondary)
            }
        }
    }
    if (s.decades.decades.isNotEmpty()) {
        item { SectionHeader("Decades") }
        item { DecadeBars(s.decades.decades) }
        s.decades.topYear?.let { y -> item { Caption("Most played year: $y", Modifier.padding(top = 8.dp), color = TextSecondary) } }
    }
    if (!early) recordsSection(s)
    if (!early) s.newToYou?.takeIf { it.count > 0 }?.let { n ->
        item { SectionHeader("New to you") }
        item { Caption(if (n.count == 1) "1 new artist" else "${n.count} new artists", Modifier.padding(bottom = 8.dp), color = TextSecondary) }
        items(n.artists.size) { i ->
            val a = n.artists[i]
            Box(Modifier.groupRowIn(20.dp, i, n.artists.size)) { StatRow(i + 1, a.name, a.firstDay?.let { "First played ${StatsFormat.dayName(it, ui.today)}" }, a.plays, 0, avatar = { dev.dickey.stereo.ui.components.InitialAvatar(a.name, a.ndArtistId) }, onClick = a.ndArtistId?.let { id -> { nav.onArtist(id) } }) }
        }
    }
    if (s.onRepeat.isNotEmpty()) {
        item { SectionHeader("On repeat") }
        item { Caption("Four plays or more in the last 7 days", Modifier.padding(bottom = 8.dp), color = TextMuted) }
        items(s.onRepeat.size) { i ->
            val r = s.onRepeat[i]
            Row(Modifier.groupRowIn(20.dp, i, s.onRepeat.size).fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(r.title.orEmpty(), fontSize = 15.sp, color = TextPrimary, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                    Text(r.artist.orEmpty(), fontSize = 14.sp, color = TextSecondary, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                }
                Text(StatsFormat.plays(r.plays), style = Tabular, fontSize = 14.sp, color = TextPrimary)
            }
        }
    }
    s.skips?.let { k ->
        item { SectionHeader("Skips") }
        item {
            Text("${Math.round(k.finishedShare * 100)}% finished", style = Tabular, fontSize = 22.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
            ProportionBar(k.finishedShare.toFloat(), Modifier.padding(top = 8.dp), fill = Accent)
        }
        if (k.mostSkipped.isNotEmpty()) {
            item { Caption("Most skipped", Modifier.padding(top = 12.dp, bottom = 8.dp)) }
            items(k.mostSkipped.size) { i ->
                val m = k.mostSkipped[i]
                Row(Modifier.groupRowIn(20.dp, i, k.mostSkipped.size).fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(m.title.orEmpty(), fontSize = 15.sp, color = TextPrimary, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                        Text(m.artist.orEmpty(), fontSize = 14.sp, color = TextSecondary, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
                    }
                    Text("${m.skipped} of ${m.started}", style = Tabular, fontSize = 14.sp, color = TextPrimary)
                }
            }
        }
    }
    s.howYouListen?.let { h ->
        item { SectionHeader("How you listen") }
        item { HowYouListenBlock(h) }
    }
    if (!early) wrappedRow(ui, nav)
    item { SourceLine(ui) }
}

private fun androidx.compose.foundation.lazy.LazyListScope.topRows(kind: String, items: List<dev.dickey.stereo.stats.RankedItem>, nav: StatsNav, range: RangeChoice) {
    items(items.size) { i ->
        Box(Modifier.groupRowIn(20.dp, i, items.size)) {
            val it = items[i]
            val open = openAction(kind, it, nav)
            StatRow(
                rank = it.rank ?: (i + 1), title = it.label, sub = it.subLine(kind), plays = it.plays, ms = it.ms,
                avatar = { ItemPicture(kind, it) }, caption = notInLibrary(it),
                onClick = open, onLongClick = itemAction(kind, it, nav),
                onClickLabel = if (open != null) "Open ${it.label}" else null,
            )
        }
    }
}

/** Tapping opens the artist, album (a song opens its album) in the library when it is there; otherwise nothing. */
fun openAction(kind: String, item: dev.dickey.stereo.stats.RankedItem, nav: StatsNav): (() -> Unit)? = when (kind) {
    "artists" -> item.ndArtistId?.let { id -> { nav.onArtist(id) } }
    "albums" -> item.ndAlbumId?.let { id -> { nav.onAlbum(id) } }
    "songs" -> item.ndAlbumId?.let { id -> { nav.onAlbum(id) } }
    "genres" -> null
    else -> null
}

/** Long press: the item's own stats page (plays and minutes by month, first and last play). */
fun itemAction(kind: String, item: dev.dickey.stereo.stats.RankedItem, nav: StatsNav): (() -> Unit)? {
    val k = when (kind) { "artists" -> "artist"; "albums" -> "album"; "songs" -> "song"; else -> return null }
    val ident = when (kind) { "artists" -> item.ndArtistId; "albums" -> item.ndAlbumId; else -> item.ndSongId } ?: item.id?.toString() ?: return null
    return { nav.onItem(k, ident) }
}

@Composable
private fun Hero(ms: Long, plays: Int, s: Summary, early: Boolean, ui: StatsUi) {
    Column(Modifier.padding(top = 22.dp)) {
        Text("Listening time", fontSize = 13.sp, color = TextMuted)
        Text(StatsFormat.duration(ms), Modifier.padding(top = 2.dp), style = Tabular, fontSize = 40.sp, fontWeight = FontWeight.ExtraBold, color = TextPrimary)
        if (!early) StatsFormat.comparison(s.deltas, s.from, s.to)?.let { Text(it, Modifier.padding(top = 2.dp), fontSize = 14.sp, color = TextSecondary) }
        Row(Modifier.padding(top = 16.dp), horizontalArrangement = Arrangement.spacedBy(32.dp)) {
            BigNumber(StatsFormat.grouped(plays), "plays")
            BigNumber(StatsFormat.grouped(s.totals.artists), "artists")
            if (!early) BigNumber("${s.streaks.current}", if (s.streaks.current == 1) "day streak" else "days streak")
        }
    }
}

@Composable
private fun MonthlyRecap(ui: StatsUi, s: Summary, nav: StatsNav) {
    val r = ui.range as? RangeChoice.Month ?: return
    if (!StatsFormat.monthFinished(r.year, r.month, ui.today)) return
    StatButton("Monthly recap", { nav.onWrapped(r.param) }, Modifier.padding(top = 16.dp), primary = true)
}

@Composable
private fun EarlyNote(ui: StatsUi, s: Summary) {
    val start = s.historyStarts?.let { StatsFormat.dayName(it, ui.today) }
    NoteCard(Modifier.padding(top = 16.dp)) {
        Text("Your history starts on ${start ?: "today"}", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = TextPrimary)
        earlyLine(ui.coverage, ui.ownOnly)?.let { Text(it, fontSize = 14.sp, color = TextSecondary) }
        Text(importState(ui.coverage, ui.ownOnly), fontSize = 14.sp, color = TextMuted)
    }
}

/** Under "Your history starts on ...": says who counted, unless the history is the imported one and its start was not Stereo's. */
fun earlyLine(c: Coverage?, ownOnly: Boolean): String? = when {
    ownOnly -> "Stereo started counting then."
    c?.spotify == "imported" -> null
    else -> "Stereo started counting then. Older listening comes from the Spotify history."
}

/** Why a range before [day], the first one with a play, is empty. */
fun beforeHistoryLine(c: Coverage?, ownOnly: Boolean, day: String): String = when {
    ownOnly -> "Stereo started counting on $day."
    c?.spotify == "imported" -> "Your history starts on $day."
    else -> "Stereo started counting on $day. Older listening comes from the Spotify history."
}

/** "Spotify history: off", "waiting for the export" or "imported Dec 7, 2026". */
fun importState(c: Coverage?, ownOnly: Boolean): String {
    if (ownOnly) return "Spotify history: off"
    if (c == null || c.spotify != "imported") return "Spotify history: waiting for the export"
    val d = c.spotifyLastRun?.let { Instant.ofEpochSecond(it).atZone(ZoneId.systemDefault()).toLocalDate() }
    return "Spotify history: imported" + (d?.let { " ${StatsFormat.dayName(it.toString(), null)}, ${it.year}" } ?: "")
}

@Composable
private fun SourceLine(ui: StatsUi) {
    if (ui.coverage == null) return
    Caption(importState(ui.coverage, ui.ownOnly), Modifier.padding(top = 28.dp))
}

private fun androidx.compose.foundation.lazy.LazyListScope.emptyRange(ui: StatsUi, s: Summary, vm: StatsViewModel, nav: StatsNav) {
    val start = s.historyStarts
    val beforeHistory = start != null && s.from < start
    item { ActivityChart(s.activity.copy(series = s.activity.series.map { it.copy(minutes = 0) }), Modifier.padding(top = 20.dp), height = 24.dp) }
    item {
        Column(Modifier.padding(top = 20.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (beforeHistory) {
                Text(StatsFormat.emptyTitle(ui.range, ui.today), fontSize = 20.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
                val day = StatsFormat.dayName(start!!, ui.today)
                Text(beforeHistoryLine(ui.coverage, ui.ownOnly, day), fontSize = 15.sp, color = TextSecondary)
                Text(importState(ui.coverage, ui.ownOnly), fontSize = 14.sp, color = TextMuted)
            } else {
                Text("No listening in this range.", fontSize = 20.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
            }
            Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                StatButton("Show all time", { vm.selectRange(RangeChoice.AllTime) }, primary = true)
                if (beforeHistory) {
                    StatButton("Jump to ${StatsFormat.dayName(start!!, ui.today)}", {
                        vm.selectRange(RangeChoice.Custom(LocalDate.parse(start), ui.today))
                    })
                }
            }
        }
    }
}

private fun androidx.compose.foundation.lazy.LazyListScope.recordsSection(s: Summary) {
    val r = s.records
    val st = s.streaks
    val rows = buildList {
        if (st.current > 0) add("Current streak" to "${st.current} ${if (st.current == 1) "day" else "days"}")
        if (st.longest > 0) add("Longest streak" to ("${st.longest} ${if (st.longest == 1) "day" else "days"}" + if (st.longestFrom != null && st.longestTo != null) ", ${StatsFormat.dayName(st.longestFrom!!)} to ${StatsFormat.dayName(st.longestTo!!)}" else ""))
        r.biggestDay?.let { add("Biggest day" to "${StatsFormat.minutes(it.minutes)}, ${StatsFormat.dayName(it.day)}") }
        r.mostPlaysDay?.let { add("Most plays in a day" to "${it.plays}, ${StatsFormat.dayName(it.day)}") }
        r.latestNight?.let { add("Latest night" to "${it.time}, ${StatsFormat.dayName(it.day)}") }
        r.mostReplayed?.let { add("Most replayed in a day" to "${it.title.orEmpty()}, ${it.plays} plays, ${StatsFormat.dayName(it.day)}") }
    }
    if (rows.isEmpty()) return
    item { SectionHeader("Records and streaks") }
    items(rows.size) { i ->
        Row(Modifier.groupRowIn(20.dp, i, rows.size).fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp), verticalAlignment = Alignment.Top) {
            Text(rows[i].first, Modifier.weight(0.45f), fontSize = 14.sp, color = TextSecondary)
            Text(rows[i].second, Modifier.weight(0.55f), fontSize = 14.sp, color = TextPrimary, textAlign = TextAlign.End)
        }
    }
}

@Composable
private fun HowYouListenBlock(h: dev.dickey.stereo.stats.HowYouListen) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (h.context.isNotEmpty()) {
            Caption("Where from")
            h.context.take(5).forEachIndexed { i, c ->
                Row { Text(contextName(c.name), Modifier.weight(1f), fontSize = 14.sp, color = TextPrimary); Text(StatsFormat.percent(c.share), style = Tabular, fontSize = 14.sp, color = TextSecondary) }
                ProportionBar(c.share.toFloat(), fill = if (i == 0) Accent else dev.dickey.stereo.ui.theme.DataMid)
            }
        }
        if (h.device.isNotEmpty()) {
            Caption("Device", Modifier.padding(top = 8.dp))
            h.device.forEach { d -> Row { Text(d.name.removePrefix("Stereo "), Modifier.weight(1f), fontSize = 14.sp, color = TextPrimary); Text(StatsFormat.percent(d.share), style = Tabular, fontSize = 14.sp, color = TextSecondary) } }
        }
        Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(32.dp)) {
            BigNumber(StatsFormat.percent(h.shuffleShare), "on shuffle")
            BigNumber(StatsFormat.percent(h.offlineShare), "offline")
        }
    }
}

private fun contextName(t: String) = when (t) { "album" -> "Albums"; "playlist" -> "Playlists"; "artist" -> "Artists"; "radio" -> "Radio"; "mix" -> "Mixes"; "search" -> "Search"; "queue" -> "Queue"; else -> t.replaceFirstChar { it.uppercase() } }

private fun androidx.compose.foundation.lazy.LazyListScope.wrappedRow(ui: StatsUi, nav: StatsNav) {
    val years = ui.wrapped?.years?.filter { it.ready }.orEmpty()
    if (years.isEmpty()) return
    item { SectionHeader("Wrapped") }
    item {
        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            years.sortedByDescending { it.year }.forEach { y -> item(key = y.year) { Chip("${y.year}", selected = false, onClick = { nav.onWrapped("${y.year}") }, description = "Open ${y.year} Wrapped") } }
        }
    }
}
