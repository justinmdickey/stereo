package dev.dickey.stereo.ui.nowplaying

import dev.dickey.stereo.ui.theme.ScrimBase
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import dev.dickey.stereo.ui.components.QuietButton
import androidx.compose.material3.ButtonDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.lyrics.Lyrics
import dev.dickey.stereo.lyrics.Origin
import dev.dickey.stereo.lyrics.Outcome
import dev.dickey.stereo.lyrics.Query
import dev.dickey.stereo.lyrics.currentLine
import dev.dickey.stereo.lyrics.displayIndex
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.LyricNextAlpha
import dev.dickey.stereo.ui.theme.LyricPastAlpha
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track
import kotlinx.coroutines.delay

/** What the view shows for the open song. */
internal sealed interface LyricsUi {
    data object Loading : LyricsUi
    data object None : LyricsUi
    data object Failed : LyricsUi
    data class Ready(val lyrics: Lyrics) : LyricsUi
}

private val EaseOutCubic = CubicBezierEasing(0.33f, 1f, 0.68f, 1f)
private const val SPINNER_DELAY_MS = 300L

/** One size for synced and unsynced lyrics: 20 sp on a 28 sp line, bold. */
@Composable
private fun lyricStyle() = MaterialTheme.typography.headlineSmall.copy(fontSize = 20.sp, lineHeight = 28.sp, fontWeight = FontWeight.Bold)

/**
 * The lyrics list of Now Playing's lyrics mode. Loads only while it is composed (so only when open), and a new song
 * reloads. [isDj] radio breaks answer "No lyrics found" without any request.
 */
@Composable
fun LyricsView(
    songId: String?, title: String, artist: String, album: String?, durationMs: Long, isDj: Boolean,
    positionMs: Long, onSeek: (Long) -> Unit, modifier: Modifier = Modifier,
    onSyncedChange: (Boolean) -> Unit = {},
    probe: ScrollProbe? = null,
) {
    val container = LocalContainer.current
    var retry by remember { mutableIntStateOf(0) }
    val ui by produceLyrics(songId, title, artist, album, durationMs, isDj, retry, container)
    val synced = (ui as? LyricsUi.Ready)?.lyrics?.let { it.synced && !it.instrumental } == true
    LaunchedEffect(synced) { onSyncedChange(synced) }
    LyricsContent(ui, positionMs, onSeek, onRetry = { retry++ }, modifier, probe = probe)
}

@Composable
internal fun LyricsContent(
    ui: LyricsUi, positionMs: Long, onSeek: (Long) -> Unit, onRetry: () -> Unit, modifier: Modifier = Modifier,
    initialPause: FollowPause = FollowPause(),
    probe: ScrollProbe? = null,
) {
    // Nothing for the first 300 ms (cache hits land inside that), then a spinner.
    var spinner by remember { mutableStateOf(false) }
    LaunchedEffect(ui is LyricsUi.Loading) {
        spinner = false
        if (ui is LyricsUi.Loading) { delay(SPINNER_DELAY_MS); spinner = true }
    }
    Box(modifier.fillMaxSize()) {
        Crossfade(ui, animationSpec = tween(180), label = "lyricsState") { u ->
            Box(Modifier.fillMaxSize()) {
                when (u) {
                    LyricsUi.Loading -> if (spinner) CircularProgressIndicator(
                        Modifier.size(24.dp).align(Alignment.Center), color = TextSecondary, strokeWidth = 2.dp, trackColor = Color.Transparent,
                    )
                    LyricsUi.None -> Message(StereoIcons.Lyrics, "No lyrics found")
                    LyricsUi.Failed -> Message(StereoIcons.Lyrics, "Couldn’t load lyrics", onRetry = onRetry)
                    is LyricsUi.Ready -> when {
                        u.lyrics.instrumental -> Message(StereoIcons.MusicNote, "Instrumental", credit = u.lyrics.origin == Origin.Lrclib)
                        u.lyrics.synced -> key(u.lyrics) { SyncedLines(u.lyrics, positionMs, onSeek, initialPause, probe) }
                        else -> key(u.lyrics) { PlainLines(u.lyrics, probe) }
                    }
                }
            }
        }
    }
}

@Composable
private fun produceLyrics(
    songId: String?, title: String, artist: String, album: String?, durationMs: Long, isDj: Boolean, retry: Int,
    container: dev.dickey.stereo.AppContainer,
): androidx.compose.runtime.State<LyricsUi> {
    val state = remember { mutableStateOf<LyricsUi>(LyricsUi.Loading) }
    val duration by androidx.compose.runtime.rememberUpdatedState(durationMs)
    // Keyed on the song: the previous result is dropped at once, and a late answer for an old song is ignored because
    // LaunchedEffect cancels the old lookup. The player publishes the new media id a beat before the new title and
    // artist (the lookup uses them), so the lookup waits for those to settle, and restarts if they change meanwhile.
    // The wait only applies to a song change while the view is open: on opening (first run) the metadata has long
    // settled, so lyrics appear during the swipe instead of after it.
    val firstRun = remember { booleanArrayOf(true) }
    LaunchedEffect(songId, title, artist, album, retry) {
        val wait = !firstRun[0]
        firstRun[0] = false
        state.value = LyricsUi.Loading
        if (songId == null || isDj) { state.value = LyricsUi.None; return@LaunchedEffect }
        if (wait) delay(300)
        val q = Query(songId, title, artist, album?.takeIf { it.isNotEmpty() }, duration.takeIf { it > 0 }?.let { (it / 1000).toInt() })
        state.value = when (val o = container.loadLyrics(q)) {
            is Outcome.Found -> LyricsUi.Ready(o.lyrics)
            Outcome.NotFound -> LyricsUi.None
            is Outcome.Failed -> LyricsUi.Failed
        }
    }
    return state
}

@Composable
private fun Message(icon: androidx.compose.ui.graphics.vector.ImageVector, text: String, credit: Boolean = false, onRetry: (() -> Unit)? = null) {
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Icon(icon, contentDescription = null, tint = TextMuted, modifier = Modifier.size(40.dp))
        Text(text, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = TextSecondary, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 12.dp))
        if (onRetry != null) QuietButton(onClick = onRetry, modifier = Modifier.padding(top = 8.dp), colors = ButtonDefaults.textButtonColors(contentColor = AccentText)) {
            Text("Try again", style = MaterialTheme.typography.labelLarge)
        }
        if (credit) Credit(Modifier.padding(top = 16.dp))
    }
}

@Composable
private fun Credit(modifier: Modifier = Modifier) {
    Text("Lyrics from LRCLIB", style = MaterialTheme.typography.bodySmall, color = TextMuted, modifier = modifier)
}

/** Fades the content to transparent over [top] at the top and [bottom] at the bottom edge. */
private fun Modifier.edgeFade(top: androidx.compose.ui.unit.Dp, bottom: androidx.compose.ui.unit.Dp): Modifier =
    graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
        drawContent()
        val h = size.height
        val t = top.toPx().coerceAtMost(h / 2)
        val b = bottom.toPx().coerceAtMost(h / 2)
        val stops = arrayOf(0f to Color.Transparent, (t / h) to ScrimBase, ((h - b) / h) to ScrimBase, 1f to Color.Transparent)
        drawRect(Brush.verticalGradient(colorStops = stops), blendMode = BlendMode.DstIn)
    }

@Composable
private fun PlainLines(l: Lyrics, probe: ScrollProbe?) {
    val plainScroll = rememberScrollState()
    TrackAtTop(probe, plainScroll)
    Column(Modifier.fillMaxSize().edgeFade(0.dp, 48.dp).verticalScroll(plainScroll).padding(top = 16.dp, bottom = 24.dp)) {
        Text("These lyrics aren’t synced to the music", fontSize = 13.sp, color = TextMuted, modifier = Modifier.padding(bottom = 12.dp))
        for (line in l.lines) {
            if (line.text.isEmpty()) Spacer(Modifier.height(20.dp))
            else Text(line.text, style = lyricStyle(), color = TextPrimary, modifier = Modifier.padding(vertical = 3.dp))
        }
        if (l.origin == Origin.Lrclib) Credit(Modifier.padding(top = 24.dp))
    }
}

@Composable
private fun SyncedLines(l: Lyrics, positionMs: Long, onSeek: (Long) -> Unit, initialPause: FollowPause, probe: ScrollProbe?) {
    val current = displayIndex(l, currentLine(l, positionMs))
    val scroll = rememberScrollState()
    TrackAtTop(probe, scroll)
    val animationsOn = LocalContext.current.let { c ->
        android.provider.Settings.Global.getFloat(c.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
    }
    val density = LocalDensity.current
    // Content-space top and height of each line, filled in by layout.
    val tops = remember(l) { IntArray(l.lines.size) { -1 } }
    var layoutTick by remember(l) { mutableIntStateOf(0) }
    var followNow by remember(l) { mutableIntStateOf(0) }
    var pause by remember(l) { mutableStateOf(initialPause) }
    var paused by remember(l) { mutableStateOf(initialPause.paused(System.currentTimeMillis())) }
    var firstPaint by remember(l) { mutableStateOf(true) }

    // Following resumes by itself when the pause runs out.
    LaunchedEffect(pause) {
        val left = pause.remainingMs(System.currentTimeMillis())
        paused = left > 0
        if (left > 0) { delay(left); paused = false }
    }
    // A scroll the finger causes (drag, then its fling) reaches this connection; our own animateScrollTo/scrollTo
    // do not dispatch nested scrolls, so they never count as manual.
    val manualScroll = remember(l) {
        object : NestedScrollConnection {
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                pause = pause.touched(System.currentTimeMillis())
                return Offset.Zero
            }
        }
    }

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val viewport = constraints.maxHeight
        Box(Modifier.fillMaxSize().edgeFade(32.dp, 48.dp).nestedScroll(manualScroll)) {
            LaunchedEffect(current, paused, followNow, viewport, layoutTick) {
                val i = current ?: return@LaunchedEffect
                if (viewport == 0 || tops[i] < 0 || paused) return@LaunchedEffect
                val target = lyricsScrollTarget(tops[i], viewport, scroll.maxValue)
                if (firstPaint || !animationsOn) scroll.scrollTo(target) else scroll.animateScrollTo(target, tween(450, easing = EaseOutCubic))
                firstPaint = false
            }
            Column(Modifier.fillMaxSize().verticalScroll(scroll)) {
                Spacer(Modifier.height(with(density) { lyricsTopPad(viewport).toDp() }))
                l.lines.forEachIndexed { i, line ->
                    val place = Modifier.fillMaxWidth().onGloballyPositioned {
                        val y = it.positionInParent().y.toInt()
                        if (tops[i] != y) { tops[i] = y; layoutTick++ }
                    }
                    if (line.text.isBlank()) {
                        Spacer(place.height(16.dp))
                    } else {
                        val target = when {
                            current == null || i > current -> LyricNextAlpha
                            i == current -> 1f
                            else -> LyricPastAlpha
                        }
                        val a by animateFloatAsState(target, tween(250), label = "lyricAlpha")
                        Text(
                            line.text, style = lyricStyle(), color = TextPrimary,
                            modifier = place.clip(RoundedCornerShape(8.dp))
                                .clickable(role = Role.Button, onClickLabel = "Play from here") {
                                    line.startMs?.let { onSeek(it) }
                                    pause = pause.cleared()
                                    followNow++
                                }
                                .padding(vertical = 6.dp).alpha(a),
                        )
                    }
                }
                if (l.origin == Origin.Lrclib) Credit(Modifier.padding(top = 8.dp))
                Spacer(Modifier.height(with(density) { lyricsBottomPad(viewport).toDp() }))
            }
        }
        Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 8.dp)) {
            AnimatedVisibility(
                visible = paused && current != null,
                enter = fadeIn(tween(180)) + slideInVertically(tween(180)) { with(density) { 8.dp.roundToPx() } },
                exit = fadeOut(tween(120)),
            ) {
                val up = current != null && pillPointsUp(tops[current], scroll.value, viewport)
                CurrentLinePill(up) { pause = pause.cleared(); followNow++ }
            }
        }
    }
}

@Composable
private fun CurrentLinePill(pointsUp: Boolean, onClick: () -> Unit) {
    Box(
        Modifier.heightIn(min = 48.dp).clickable(role = Role.Button, onClickLabel = "Current line", indication = null,
            interactionSource = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Surface(shape = RoundedCornerShape(18.dp), color = Raised, border = BorderStroke(1.dp, Track), modifier = Modifier.height(36.dp)) {
            Row(Modifier.padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(if (pointsUp) StereoIcons.ArrowUp else StereoIcons.ArrowDown, contentDescription = null, tint = AccentText, modifier = Modifier.size(18.dp))
                Text("Current line", style = MaterialTheme.typography.labelLarge, color = AccentText)
            }
        }
    }
}

/** Tells the swipe logic whether this list is at its top; reset when the list leaves the screen. */
@Composable
private fun TrackAtTop(probe: ScrollProbe?, scroll: androidx.compose.foundation.ScrollState) {
    androidx.compose.runtime.DisposableEffect(probe, scroll) {
        val f = { scroll.value == 0 }
        probe?.atTop = f
        onDispose { if (probe?.atTop === f) probe.atTop = { true } }
    }
}
