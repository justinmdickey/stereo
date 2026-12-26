package dev.dickey.stereo.ui.stats

import dev.dickey.stereo.ui.components.groupRowIn
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.stats.GenreItem
import dev.dickey.stereo.stats.RangeChoice
import dev.dickey.stereo.stats.RankedItem
import dev.dickey.stereo.stats.StatsFormat
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private const val PAGE = 50

/** A top list in full: Plays/Time chips, proportion bars, rank-change words, Load more 50 at a time. */
@Composable
fun TopListScreen(kind: String, nav: StatsNav) {
    val container = LocalContainer.current
    val stats = currentStats()
    val range = remember { container.statsPrefs.range.value }
    val today = remember { java.time.LocalDate.now() }
    var sort by remember { mutableStateOf("plays") }
    var items by remember { mutableStateOf<List<RankedItem>>(emptyList()) }
    var genres by remember { mutableStateOf<List<GenreItem>>(emptyList()) }
    var total by remember { mutableStateOf(0) }
    var hasPrevious by remember { mutableStateOf(false) }
    var loading by remember { mutableStateOf(true) }
    var failed by remember { mutableStateOf(false) }
    var offlineTime by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    // Page one comes from the cached bundle when the range has it (works offline for Plays); more pages need the server.
    val cached = remember(kind, range, stats) { stats.cache()?.bundle?.ranges?.get(range.param)?.takeIf { range !is RangeChoice.Custom }?.top50 }

    suspend fun load(reset: Boolean) {
        loading = true; failed = false; offlineTime = false
        val offset = if (reset) 0 else if (kind == "genres") genres.size else items.size
        try {
            val page = stats.top(
                kind, range.param, sort, PAGE, offset,
                (range as? RangeChoice.Custom)?.from?.toString(), (range as? RangeChoice.Custom)?.to?.toString(),
            )
            total = page.total; hasPrevious = page.hasPrevious
            if (kind == "genres") genres = if (reset) page.genres else genres + page.genres
            else items = if (reset) page.items else items + page.items
        } catch (e: CancellationException) { throw e } catch (_: Exception) {
            if (reset && sort == "plays" && cached != null) {
                items = when (kind) { "artists" -> cached.artists; "songs" -> cached.songs; "albums" -> cached.albums; else -> emptyList() }
                genres = if (kind == "genres") cached.genres else emptyList()
                total = items.size.coerceAtLeast(genres.size)
            } else if (reset && sort == "time") { offlineTime = true; sort = "plays" }
            else failed = true
        }
        loading = false
    }
    LaunchedEffect(sort, stats) { load(true) }

    val title = when (kind) { "artists" -> "Top artists"; "songs" -> "Top songs"; "albums" -> "Top albums"; else -> "Top genres" }
    val shown = if (kind == "genres") genres.size else items.size
    val maxV = if (kind == "genres") genres.maxOfOrNull { if (sort == "time") it.ms.toDouble() else it.plays } ?: 0.0
               else items.maxOfOrNull { if (sort == "time") it.ms.toDouble() else it.plays.toDouble() } ?: 0.0

    Column(Modifier.fillMaxSize()) {
        StereoIconButton(StereoIcons.Back, "Back", nav.onBack, Modifier.padding(start = 8.dp, top = 4.dp))
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 24.dp)) {
            item {
                Text(title, fontSize = 28.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
                Caption(StatsFormat.pickedName(range) ?: RangeChoice.quickChips.firstOrNull { it.second == range }?.first.orEmpty(), Modifier.padding(top = 2.dp))
                Row(Modifier.padding(top = 12.dp, bottom = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Chip("Plays", selected = sort == "plays", onClick = { sort = "plays" })
                    Chip("Time", selected = sort == "time", onClick = { sort = "time" })
                }
                if (offlineTime) Caption("Time order needs a connection", Modifier.padding(top = 8.dp), color = TextSecondary)
            }
            if (kind == "genres") {
                items(genres.size) { i ->
                    val g = genres[i]
                    Box(Modifier.groupRowIn(20.dp, i, genres.size)) { GenreLine(g.rank ?: (i + 1), g.name, g.plays, g.ms, (if (sort == "time") g.ms.toDouble() else g.plays), maxV, onClick = { nav.onGenre(g.name) }) }
                }
            } else {
                items(items.size) { i ->
                    Box(Modifier.groupRowIn(20.dp, i, items.size)) {
                        val it = items[i]
                        val v = if (sort == "time") it.ms.toDouble() else it.plays.toDouble()
                        val open = openAction(kind, it, nav)
                        StatRow(
                            rank = it.rank ?: (i + 1), title = it.label, sub = it.subLine(kind), plays = it.plays, ms = it.ms,
                            avatar = { ItemPicture(kind, it) }, caption = notInLibrary(it),
                            bar = if (maxV > 0) (v / maxV).toFloat() else null,
                            change = StatsFormat.rankChange(it.rank ?: (i + 1), it.previousRank, hasPrevious),
                            onClick = open, onLongClick = itemAction(kind, it, nav),
                            onClickLabel = if (open != null) "Open ${it.label}" else null,
                        )
                    }
                }
            }
            item {
                Box(Modifier.fillMaxWidth().padding(top = 12.dp), contentAlignment = Alignment.Center) {
                    when {
                        loading -> CircularProgressIndicator(color = AccentText)
                        failed -> StatButton("Try again", { scope.launch { load(shown == 0) } })
                        shown in 1 until total -> StatButton("Load more", { scope.launch { load(false) } })
                        shown == 0 -> Text("Nothing here yet.", color = TextMuted)
                    }
                }
            }
        }
    }
}

@Composable
private fun GenreLine(rank: Int, name: String, plays: Double, ms: Long, v: Double, max: Double, onClick: () -> Unit) {
    StatRow(
        rank = rank, title = name, sub = null, plays = Math.round(plays).toInt(), ms = ms,
        avatar = { Box(Modifier.padding(0.dp)) {} },
        bar = if (max > 0) (v / max).toFloat() else null,
        onClick = onClick,
    )
}
