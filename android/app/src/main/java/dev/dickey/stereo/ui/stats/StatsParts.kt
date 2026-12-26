package dev.dickey.stereo.ui.stats

import dev.dickey.stereo.ui.components.LineButton
import androidx.compose.ui.draw.alpha
import dev.dickey.stereo.ui.components.Chevron
import dev.dickey.stereo.ui.components.group
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.stats.StatsRepository
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.stats.Activity
import dev.dickey.stereo.stats.ClockData
import dev.dickey.stereo.stats.DecadeShare
import dev.dickey.stereo.stats.GenreItem
import dev.dickey.stereo.stats.RankedItem
import dev.dickey.stereo.stats.StatsFormat
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.InitialAvatar
import dev.dickey.stereo.ui.components.NoCoverArt
import dev.dickey.stereo.ui.components.SongThumb
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentDim
import dev.dickey.stereo.ui.theme.DataHigh
import dev.dickey.stereo.ui.theme.DataMid
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track
import java.time.LocalDate

/** Tabular figures: the numbers on the right of a list line up. */
val Tabular = TextStyle(fontFeatureSettings = "tnum")

@Composable
fun SectionHeader(title: String, onSeeAll: (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth().padding(top = 28.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f), fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = TextPrimary)
        if (onSeeAll != null) {
            LineButton("See all", onSeeAll, Modifier.semantics { contentDescription = "See all $title" })
        }
    }
}

/** A line of small grey text under a title or a chart. */
@Composable
fun Caption(text: String, modifier: Modifier = Modifier, color: Color = TextMuted) {
    Text(text, modifier, fontSize = 13.sp, color = color)
}

/** One list line: rank, picture, name and sub line, plays over time on the right, optional proportion bar and rank change. */
@Composable
fun StatRow(
    rank: Int,
    title: String,
    sub: String?,
    plays: Int,
    ms: Long,
    modifier: Modifier = Modifier,
    avatar: @Composable () -> Unit,
    bar: Float? = null,
    change: String? = null,
    caption: String? = null,
    onClick: (() -> Unit)? = null,
    onLongClick: (() -> Unit)? = null,
    onClickLabel: String? = null,
) {
    val click = if (onClick != null || onLongClick != null) Modifier.combinedClickable(onClickLabel = onClickLabel, onLongClickLabel = if (onLongClick != null) "Show stats" else null, onLongClick = onLongClick, onClick = onClick ?: {}) else Modifier
    Row(modifier.fillMaxWidth().heightIn(min = 64.dp).then(click).padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("$rank", Modifier.width(26.dp), style = Tabular, fontSize = 14.sp, color = TextMuted)
        avatar()
        Column(Modifier.weight(1f).padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, fontSize = 15.sp, fontWeight = FontWeight.Medium, color = TextPrimary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val line = listOfNotNull(sub, caption).joinToString(" · ")
            if (line.isNotEmpty()) Text(line, fontSize = 14.sp, color = TextSecondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (bar != null) ProportionBar(bar, Modifier.padding(top = 4.dp))
            if (change != null) Text(change, color = TextSecondary, style = Tabular.merge(MaterialTheme.typography.bodySmall))
        }
        Column(horizontalAlignment = Alignment.End) {
            Text(StatsFormat.plays(plays), style = Tabular, fontSize = 14.sp, color = TextPrimary)
            Text(StatsFormat.duration(ms), style = Tabular, fontSize = 13.sp, color = TextMuted)
        }
        // Every row keeps the chevron's room, so the bars of a list line up.
        Chevron(Modifier.padding(start = 4.dp).alpha(if (onClick != null) 1f else 0f))
    }
}

@Composable
fun ProportionBar(fraction: Float, modifier: Modifier = Modifier, fill: Color = DataMid) {
    Box(modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)).background(Track)) {
        Box(Modifier.fillMaxWidth(fraction.coerceIn(0.02f, 1f)).height(4.dp).clip(RoundedCornerShape(2.dp)).background(fill))
    }
}

/** The 48 dp picture of a ranked item: a round avatar for artists, a cover for albums and songs; a placeholder when not in the library. */
@Composable
fun ItemPicture(kind: String, item: RankedItem, size: Dp = 48.dp) {
    when (kind) {
        "artists" -> InitialAvatar(item.label, item.ndArtistId, size = size)
        "albums" -> if (item.ndAlbumId != null) CoverImage(item.ndAlbumId, Modifier.size(size), sizePx = 128, radius = 6.dp) else Placeholder(item.label, size)
        else -> {
            val cover = item.ndAlbumId ?: item.ndSongId
            if (cover != null) SongThumb(cover, Modifier.size(size)) else Placeholder(item.label, size)
        }
    }
}

@Composable
fun Placeholder(name: String, size: Dp = 48.dp) {
    Box(Modifier.size(size).clip(RoundedCornerShape(6.dp)).background(Raised)) { NoCoverArt() }
}

/** "Not in library" caption for an item the server could not match, otherwise null. */
fun notInLibrary(item: RankedItem): String? = if (item.inLibrary) null else "Not in library"

fun RankedItem.subLine(kind: String): String? = when (kind) {
    "songs" -> listOfNotNull(artist, album).joinToString(" · ").ifEmpty { null }
    "albums" -> artist
    else -> null
}

// ---- charts ----

/** Bars of minutes: the peak in accent, the rest in DataMid. Labels depend on the granularity. */
@Composable
fun ActivityChart(a: Activity, modifier: Modifier = Modifier, height: Dp = 96.dp) {
    val series = a.series
    if (series.isEmpty()) return
    val max = series.maxOf { it.minutes }
    val peak = if (max > 0) series.indexOfFirst { it.minutes == max } else -1
    val desc = if (peak >= 0) "Listening activity. Busiest ${activityKeyName(a.granularity, series[peak].key)}, ${StatsFormat.minutes(max)}." else "No listening in this range."
    Column(modifier.fillMaxWidth().semantics { contentDescription = desc }) {
        Canvas(Modifier.fillMaxWidth().height(height)) {
            val n = series.size
            val gap = if (n > 40) 1.dp.toPx() else 3.dp.toPx()
            val bw = ((size.width - gap * (n - 1)) / n).coerceAtLeast(1f)
            series.forEachIndexed { i, p ->
                val h = if (max == 0) 2.dp.toPx() else (p.minutes.toFloat() / max * size.height).coerceAtLeast(2.dp.toPx())
                val color = when { max == 0 -> Track; i == peak -> Accent; p.minutes == 0 -> Track; else -> DataMid }
                drawRoundRect(color, Offset(i * (bw + gap), size.height - h), Size(bw, h), CornerRadius(minOf(bw / 2, 2.dp.toPx())))
            }
        }
        val labels = activityLabels(a)
        if (labels.isNotEmpty()) {
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = if (labels.size == series.size) Arrangement.SpaceBetween else Arrangement.SpaceBetween) {
                labels.forEach { Text(it, fontSize = 11.sp, color = TextMuted, textAlign = TextAlign.Center) }
            }
        }
    }
}

private fun activityKeyName(granularity: String, key: String): String = when (granularity) {
    "month" -> runCatching { "${StatsFormat.monthShort(key.substring(5, 7).toInt())} ${key.take(4)}" }.getOrDefault(key)
    "week" -> "week of ${StatsFormat.dayName(key)}"
    else -> StatsFormat.dayName(key)
}

/** Seven bars get a weekday letter each; longer series label their first and last bar (and the middle one). */
fun activityLabels(a: Activity): List<String> {
    val s = a.series
    if (s.isEmpty()) return emptyList()
    if (a.granularity == "day" && s.size <= 7) {
        return s.map { p -> runCatching { LocalDate.parse(p.key).dayOfWeek.name.first().toString() }.getOrDefault("") }
    }
    val names = listOf(0, s.size / 2, s.size - 1).distinct().map { activityKeyName(a.granularity, s[it].key).removePrefix("week of ") }
    return names
}

/** 7 x 24 grid in five steps: Raised, AccentDim, DataMid, DataHigh, Accent (never text). */
@Composable
fun ClockGrid(clock: ClockData, modifier: Modifier = Modifier) {
    val grid = clock.grid
    if (grid.size != 7) return
    val max = grid.maxOf { it.maxOrNull() ?: 0 }
    val desc = "Listening clock. Busiest hour ${clock.busiestHour?.let { StatsFormat.hourName(it) } ?: "unknown"}, busiest day ${clock.busiestWeekday?.let { StatsFormat.weekday(it) } ?: "unknown"}."
    Column(modifier.fillMaxWidth().semantics { contentDescription = desc }) {
        Row {
            Column(Modifier.width(22.dp).height(112.dp), verticalArrangement = Arrangement.SpaceBetween) {
                "MTWTFSS".forEach { Text("$it", fontSize = 10.sp, color = TextMuted) }
            }
            Canvas(Modifier.fillMaxWidth().height(112.dp)) {
                val gap = 2.dp.toPx()
                val cw = (size.width - gap * 23) / 24
                val ch = (size.height - gap * 6) / 7
                for (d in 0 until 7) for (h in 0 until 24) {
                    val v = grid[d].getOrElse(h) { 0 }
                    drawRoundRect(clockColor(v, max), Offset(h * (cw + gap), d * (ch + gap)), Size(cw, ch), CornerRadius(2.dp.toPx()))
                }
            }
        }
        Row(Modifier.fillMaxWidth().padding(start = 22.dp, top = 6.dp), horizontalArrangement = Arrangement.SpaceBetween) {
            listOf("12 am", "6 am", "12 pm", "6 pm", "11 pm").forEach { Text(it, fontSize = 11.sp, color = TextMuted) }
        }
    }
}

/** The five steps of the clock. Zero is Raised; the rest split the busiest cell into quarters. */
fun clockColor(v: Int, max: Int): Color = when {
    v <= 0 || max <= 0 -> Raised
    v * 4 <= max -> AccentDim
    v * 2 <= max -> DataMid
    v * 4 <= max * 3 -> DataHigh
    else -> Accent
}

@Composable
fun GenreBars(genres: List<GenreItem>) {
    val top = genres.firstOrNull()?.share ?: return
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        genres.forEachIndexed { i, g ->
            Column {
                Row {
                    Text(g.name, Modifier.weight(1f), fontSize = 14.sp, color = TextPrimary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(StatsFormat.percent(g.share), style = Tabular, fontSize = 14.sp, color = TextSecondary)
                }
                ProportionBar((g.share / top).toFloat(), Modifier.padding(top = 4.dp), fill = if (i == 0) Accent else DataMid)
            }
        }
    }
}

/** Vertical bars per decade; the top decade in accent. */
@Composable
fun DecadeBars(decades: List<DecadeShare>) {
    val maxShare = decades.maxOfOrNull { it.share } ?: return
    val topIdx = decades.indexOfFirst { it.share == maxShare }
    Column(Modifier.fillMaxWidth().semantics { contentDescription = "Decades. Most played: ${decades[topIdx].decade}s." }) {
        Canvas(Modifier.fillMaxWidth().height(72.dp)) {
            val n = decades.size
            val gap = 6.dp.toPx()
            val bw = ((size.width - gap * (n - 1)) / n).coerceAtLeast(1f)
            decades.forEachIndexed { i, d ->
                val h = (d.share / maxShare * size.height).toFloat().coerceAtLeast(2.dp.toPx())
                drawRoundRect(if (i == topIdx) Accent else DataMid, Offset(i * (bw + gap), size.height - h), Size(bw, h), CornerRadius(2.dp.toPx()))
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 6.dp), horizontalArrangement = Arrangement.SpaceBetween) {
            decades.forEach { Text("${it.decade}s", fontSize = 11.sp, color = TextMuted) }
        }
    }
}

/** A raised card for notes (early data, empty states). */
@Composable
fun NoteCard(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Column(modifier.fillMaxWidth().group(Raised).padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) { content() }
}

/** The stats as "Include Spotify history" is set: another object, with other numbers, once the setting changes. */
@Composable
fun currentStats(): StatsRepository {
    val container = LocalContainer.current
    val setting by container.statsPrefs.spotify.collectAsState()
    return remember(setting, container.accountKey()) { container.stats }
}

/** Pill chip: accent when selected. [dim] for the offline-looking Time chip. */
@Composable
fun Chip(label: String, selected: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, dim: Boolean = false, description: String? = null) {
    val bg = if (selected) Accent else Raised
    val fg = if (selected) OnAccent else if (dim) TextMuted else TextPrimary
    Box(
        modifier.heightIn(min = 36.dp).clip(RoundedCornerShape(18.dp)).background(bg)
            .clickable(onClickLabel = description ?: label, onClick = onClick).padding(horizontal = 14.dp),
        contentAlignment = Alignment.Center,
    ) { Text(label, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = fg, maxLines = 1) }
}

@Composable
fun StatButton(label: String, onClick: () -> Unit, modifier: Modifier = Modifier, primary: Boolean = false) {
    Box(
        modifier.heightIn(min = 44.dp).clip(RoundedCornerShape(22.dp)).background(if (primary) Accent else Raised)
            .clickable(onClick = onClick).padding(horizontal = 18.dp),
        contentAlignment = Alignment.Center,
    ) { Text(label, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = if (primary) OnAccent else TextPrimary) }
}

/** Three numbers under the hero: a big figure over a small label. */
@Composable
fun BigNumber(value: String, label: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(value, style = Tabular, fontSize = 22.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
        Text(label, fontSize = 13.sp, color = TextMuted)
    }
}

/** Day bars for the Home card: seven small columns, the peak in accent. */
@Composable
fun MiniBars(values: List<Int>, modifier: Modifier = Modifier) {
    val max = values.maxOrNull() ?: 0
    val peak = if (max > 0) values.indexOfFirst { it == max } else -1
    Canvas(modifier) {
        val n = values.size.coerceAtLeast(1)
        val gap = 4.dp.toPx()
        val bw = (size.width - gap * (n - 1)) / n
        values.forEachIndexed { i, v ->
            val h = if (max == 0) 3.dp.toPx() else (v.toFloat() / max * size.height).coerceAtLeast(3.dp.toPx())
            drawRoundRect(if (i == peak) Accent else if (v == 0) Track else DataMid, Offset(i * (bw + gap), size.height - h), Size(bw, h), CornerRadius(2.dp.toPx()))
        }
    }
}

