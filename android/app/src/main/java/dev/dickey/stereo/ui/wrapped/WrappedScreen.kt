package dev.dickey.stereo.ui.wrapped

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateIntAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.stats.StatsFormat
import dev.dickey.stereo.stats.WrappedCard
import dev.dickey.stereo.stats.WrappedDeck
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.stats.Caption
import dev.dickey.stereo.ui.stats.ClockGrid
import dev.dickey.stereo.ui.stats.MiniBars
import dev.dickey.stereo.ui.stats.StatButton
import dev.dickey.stereo.ui.stats.Tabular
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track
import kotlinx.coroutines.CancellationException

private const val CARD_MS = 8000f

/** True when the system animation scale is off: Wrapped then stops auto-advancing and counting up. */
@Composable
fun rememberReduceMotion(): Boolean {
    val ctx = LocalContext.current
    return remember {
        runCatching { android.provider.Settings.Global.getFloat(ctx.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f }.getOrDefault(false)
    }
}

/** Wrapped for [period] ("2026" or "2026-11") as a full-screen card player. */
@Composable
fun WrappedScreen(period: String, onClose: () -> Unit) {
    val container = LocalContainer.current
    var deck by remember(period) { mutableStateOf<WrappedDeck?>(null) }
    var failed by remember(period) { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(period, attempt) {
        failed = false
        val d = try { container.stats.deck(period) } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
        if (d == null) failed = true else deck = d
    }
    BackHandler(onBack = onClose)
    Box(Modifier.fillMaxSize().background(Background).statusBarsPadding().navigationBarsPadding()) {
        val d = deck
        when {
            d != null && d.cards.isNotEmpty() -> Player(d, onClose)
            d != null -> Closing("This Wrapped is not ready yet.", onClose)
            failed -> Column(Modifier.fillMaxSize().padding(24.dp), Arrangement.Center, Alignment.CenterHorizontally) {
                Text("Wrapped needs a connection the first time.", color = TextSecondary)
                Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    StatButton("Try again", { attempt++ }, primary = true)
                    StatButton("Close", onClose)
                }
            }
            else -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = AccentText) }
        }
    }
}

@Composable
private fun Closing(message: String, onClose: () -> Unit) {
    Column(Modifier.fillMaxSize().padding(24.dp), Arrangement.Center, Alignment.CenterHorizontally) {
        Text(message, color = TextSecondary)
        StatButton("Close", onClose, Modifier.padding(top = 12.dp))
    }
}

@Composable
private fun Player(deck: WrappedDeck, onClose: () -> Unit) {
    val reduce = rememberReduceMotion()
    val ctx = LocalContext.current
    var index by remember { mutableIntStateOf(0) }
    var progress by remember { mutableFloatStateOf(0f) }
    var held by remember { mutableStateOf(false) }
    val last = deck.cards.lastIndex
    fun go(i: Int) { index = i.coerceIn(0, last); progress = 0f }

    // Eight seconds per card; hold to pause; no auto-advance under reduce-motion. The last card stays.
    LaunchedEffect(index, held, reduce) {
        if (held || reduce || index >= last) return@LaunchedEffect
        var prev = androidx.compose.runtime.withFrameNanos { it }
        while (progress < 1f) {
            val now = androidx.compose.runtime.withFrameNanos { it }
            progress += (now - prev) / 1_000_000f / CARD_MS
            prev = now
        }
        go(index + 1)
    }

    Box(
        Modifier.fillMaxSize()
            .pointerInput(index) {
                detectTapGestures(
                    onPress = { held = true; try { tryAwaitRelease() } finally { held = false } },
                    onTap = { o -> if (o.x < size.width / 3f) { if (index == 0) progress = 0f else go(index - 1) } else if (index < last) go(index + 1) },
                )
            }
            .pointerInput(index) {
                var dx = 0f
                detectHorizontalDragGestures(onDragStart = { dx = 0f }, onDragEnd = { if (dx < -80f) go(index + 1) else if (dx > 80f) go(index - 1) }) { _, d -> dx += d }
            },
    ) {
        val card = deck.cards[index]
        val text = WrappedContent.text(card, deck)
        CardBody(card, text, reduce, key = index)
        Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                deck.cards.forEachIndexed { i, _ ->
                    val f = if (i < index) 1f else if (i == index) (if (reduce) 1f else progress.coerceIn(0f, 1f)) else 0f
                    Box(Modifier.weight(1f).height(3.dp).clip(RoundedCornerShape(2.dp)).background(Track)) {
                        Box(Modifier.fillMaxWidth(f).fillMaxHeight().background(TextPrimary))
                    }
                }
            }
            Row(Modifier.fillMaxWidth().padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(WrappedContent.title(deck), Modifier.weight(1f).padding(start = 8.dp), fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = AccentText)
                StereoIconButton(StereoIcons.Close, "Close", onClose)
            }
        }
        if (index == last) {
            StatButton("Share", { WrappedShare.share(ctx, text, WrappedContent.title(deck)) }, Modifier.align(Alignment.BottomCenter).padding(bottom = 24.dp), primary = true)
        } else {
            Caption("Tap to continue", Modifier.align(Alignment.BottomCenter).padding(bottom = 16.dp), color = TextMuted)
        }
    }
}

@Composable
private fun CardBody(card: WrappedCard, t: WText, reduce: Boolean, key: Int) {
    val target = t.bigNumber ?: 0
    // The count-up restarts with each card: re-keying gives a fresh state.
    androidx.compose.runtime.key(key) {
        var start by remember { mutableStateOf(reduce) }
        LaunchedEffect(Unit) { start = true }
        val n by animateIntAsState(if (start) target else 0, tween(if (reduce) 0 else 1200), label = "n")
        Column(Modifier.fillMaxSize().padding(horizontal = 28.dp).padding(top = 96.dp, bottom = 88.dp), verticalArrangement = Arrangement.Center) {
            Text(t.kicker, fontSize = 20.sp, color = TextSecondary)
            if (t.bigNumber != null) Text(StatsFormat.grouped(n), Modifier.padding(top = 12.dp), style = Tabular, fontSize = 72.sp, fontWeight = FontWeight.ExtraBold, color = TextPrimary)
            else if (t.big != null) Text(t.big, Modifier.padding(top = 12.dp), fontSize = if (t.big.length > 14) 40.sp else 60.sp, fontWeight = FontWeight.ExtraBold, color = TextPrimary, maxLines = 3)
            t.bigLabel?.let { Text(it, fontSize = 22.sp, color = AccentText, modifier = Modifier.padding(top = 4.dp)) }
            if (card.type == "minutes" && !card.months.isNullOrEmpty()) MiniBars(card.months.map { it.minutes }, Modifier.fillMaxWidth().height(72.dp).padding(top = 20.dp))
            if (card.type == "clock" && card.grid.size == 7) ClockGrid(dev.dickey.stereo.stats.ClockData(card.grid, card.busiestHour, card.busiestWeekday), Modifier.padding(top = 20.dp))
            Column(Modifier.padding(top = 24.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                t.lines.take(10).forEach { l ->
                    Row(Modifier.fillMaxWidth()) {
                        Text(l.left, Modifier.weight(1f), fontSize = 18.sp, color = TextPrimary, maxLines = 2)
                        l.right?.let { Text(it, Modifier.padding(start = 12.dp), fontSize = 15.sp, color = TextSecondary, maxLines = 1) }
                    }
                }
            }
            t.footer?.let { Text(it, Modifier.padding(top = 20.dp), fontSize = 15.sp, color = TextMuted) }
        }
    }
}
