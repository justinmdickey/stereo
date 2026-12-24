package dev.dickey.stereo.ui.stats

import dev.dickey.stereo.ui.components.groupRowIn
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.stats.ItemDetail
import dev.dickey.stereo.stats.StatsFormat
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.CancellationException

/** A small page for one artist, album or song: all-time plays and time, first and last play, plays by month. Needs a connection. */
@Composable
fun ItemStatsScreen(kind: String, ident: String, nav: StatsNav) {
    val container = LocalContainer.current
    var detail by remember { mutableStateOf<ItemDetail?>(null) }
    var failed by remember { mutableStateOf(false) }
    var attempt by remember { mutableStateOf(0) }
    LaunchedEffect(kind, ident, attempt) {
        failed = false
        try { detail = container.statsApi.item(kind, ident) } catch (e: CancellationException) { throw e } catch (_: Exception) { failed = true }
    }
    Column(Modifier.fillMaxSize()) {
        StereoIconButton(StereoIcons.Back, "Back", nav.onBack, Modifier.padding(start = 8.dp, top = 4.dp))
        val d = detail
        when {
            d != null -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 24.dp)) {
                item {
                    Text(d.name, fontSize = 26.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
                    Caption(kind.replaceFirstChar { it.uppercase() }, Modifier.padding(top = 2.dp))
                    Column(Modifier.padding(top = 16.dp)) {
                        BigNumber(StatsFormat.duration(d.msAllTime), "listening time, all time")
                        BigNumber(StatsFormat.plays(d.playsAllTime), "all time", Modifier.padding(top = 12.dp))
                    }
                    d.firstPlay?.let { Text("First played ${StatsFormat.dayName(it.take(10), java.time.LocalDate.now())}", Modifier.padding(top = 12.dp), fontSize = 14.sp, color = TextSecondary) }
                    d.lastPlay?.let { Text("Last played ${StatsFormat.dayName(it.take(10), java.time.LocalDate.now())}", fontSize = 14.sp, color = TextSecondary) }
                }
                if (d.byMonth.isNotEmpty()) {
                    item { SectionHeader("By month") }
                    item { MiniBars(d.byMonth.map { it.minutes }, Modifier.fillMaxWidth().height(80.dp)) }
                }
                if (d.rankHistory.isNotEmpty()) {
                    item { SectionHeader("Rank by year") }
                    items(d.rankHistory.size) { i ->
                        val r = d.rankHistory[i]
                        Text("${r.year}   ${r.rank?.let { "#$it" } ?: "not ranked"}", Modifier.groupRowIn(20.dp, i, d.rankHistory.size).fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp), fontSize = 14.sp, color = TextPrimary)
                    }
                }
            }
            failed -> Column(Modifier.fillMaxSize().padding(24.dp), verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
                Text("This needs a connection.", color = TextSecondary)
                StatButton("Try again", { attempt++ }, Modifier.padding(top = 12.dp))
            }
            else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = AccentText) }
        }
    }
}
