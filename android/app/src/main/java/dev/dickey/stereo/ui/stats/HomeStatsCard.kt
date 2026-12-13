package dev.dickey.stereo.ui.stats

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.stats.StatsFormat
import dev.dickey.stereo.stats.Summary
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.CancellationException
import java.time.LocalDate

/** Home's "Your week" card. Hidden until the cached bundle's all-time range has at least one counted play. */
@Composable
fun HomeStatsCard(onOpen: () -> Unit, onWrapped: (String) -> Unit) {
    val container = LocalContainer.current
    var tick by remember { mutableStateOf(0) }
    // While the cache holds no plays the card tries again (at most every 5 minutes) when Home is shown.
    LaunchedEffect(Unit) {
        val c = container.stats.cache()
        val empty = c?.bundle?.ranges?.get("all")?.totals?.plays?.let { it == 0 } ?: true
        val last = c?.checkedAt ?: 0L
        if (empty && System.currentTimeMillis() - last > 5 * 60_000L) {
            try { container.playReporter.flush(); container.stats.refreshBundle(); tick++ } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        }
    }
    val cache = remember(tick) { container.stats.cache() }
    val all = cache?.bundle?.ranges?.get("all")
    if (all == null || all.totals.plays < 1) return
    val week: Summary = cache.bundle.ranges["7d"] ?: return
    val today = LocalDate.now()
    val wrappedYear = StatsFormat.wrappedCaptionYear(today, cache.wrappedList?.years?.any { it.ready && it.year == (if (today.monthValue == 12) today.year else today.year - 1) } == true)
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp).clip(RoundedCornerShape(12.dp)).background(Raised)
            .clickable(onClickLabel = "Open your stats", onClick = onOpen).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("Your week", fontSize = 13.sp, color = TextMuted)
        Row(verticalAlignment = Alignment.Bottom) {
            Text(StatsFormat.duration(week.totals.ms), Modifier.weight(1f), style = Tabular, fontSize = 26.sp, fontWeight = FontWeight.ExtraBold, color = TextPrimary)
            Text(StatsFormat.plays(week.totals.plays), style = Tabular, fontSize = 14.sp, color = TextSecondary)
        }
        MiniBars(week.activity.series.takeLast(7).map { it.minutes }, Modifier.fillMaxWidth().height(36.dp))
        if (wrappedYear != null) {
            Text("Your $wrappedYear Wrapped is ready", Modifier.clickable(onClickLabel = "Open $wrappedYear Wrapped") { onWrapped("$wrappedYear") }.padding(top = 4.dp), fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = dev.dickey.stereo.ui.theme.AccentText)
        }
    }
}
