package dev.dickey.stereo.ui.nowplaying
import dev.dickey.stereo.ui.theme.ScrimAlpha
import dev.dickey.stereo.ui.theme.ScrimBase
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import dev.dickey.stereo.ui.queue.QueueList
import dev.dickey.stereo.ui.theme.Motion

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.material3.TextButton
import androidx.compose.material3.ButtonDefaults
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.lerp
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.background
import androidx.compose.foundation.basicMarquee
import androidx.compose.runtime.key
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.offset
import androidx.compose.animation.core.animate
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.IntOffset
import dev.dickey.stereo.ui.playlists.AddToPlaylistDialog
import kotlinx.coroutines.launch
import kotlinx.coroutines.Job
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Velocity
import kotlin.math.roundToInt
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.media3.common.Player
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.R
import dev.dickey.stereo.data.TimeFormat
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.AccentDim
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.components.SeekBar
import dev.dickey.stereo.ui.components.swipeToSkip
import dev.dickey.stereo.data.formatQuality
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.foundation.layout.heightIn
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.playback.PlaySource
import dev.dickey.stereo.playback.SleepChoice
import dev.dickey.stereo.playback.SleepTimerText
import android.os.SystemClock
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import dev.dickey.stereo.ui.theme.Raised
import kotlinx.coroutines.delay
import java.io.IOException

@Composable
fun NowPlayingScreen(onClose: () -> Unit, onAlbum: (String) -> Unit = {}, onArtist: (String) -> Unit = {}) {
    val container = LocalContainer.current
    val playback = container.playback
    val radio by container.radio.state.collectAsState()
    val s by playback.state.collectAsState()
    val sleep by playback.sleepTimer.collectAsState()
    // The countdown text refreshes while a timed sleep timer runs.
    var tick by remember { mutableStateOf(0) }
    LaunchedEffect(sleep) { while (sleep.endAtMs != null) { delay(15_000); tick++ } }
    // After a seek the bar holds the target until the player has had time to report the new position.
    var pendingSeek by remember(s.mediaId) { mutableStateOf<Long?>(null) }
    LaunchedEffect(pendingSeek) {
        if (pendingSeek != null) {
            delay(900)
            pendingSeek = null
        }
    }
    val position = pendingSeek ?: s.positionMs

    val context = androidx.compose.ui.platform.LocalContext.current
    var adding by remember { mutableStateOf(false) }
    if (adding) s.mediaId?.let { AddToPlaylistDialog(listOf(it), s.title.ifEmpty { "song" }, onDismiss = { adding = false }) }

    // Swipe down anywhere to close: the page follows the finger, and lets go past a quarter of the screen (or on a
    // quick flick) slides away; anything less springs back. Horizontal drags (the seek bar) are not affected.
    val scope = rememberCoroutineScope()
    // Three views, one at a time: Main (the art), Lyrics, Queue. A sub-view replaces the art; it loads only while shown.
    var subOpen by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf(false) }
    // The sub-view the swipe up opens: the last one used.
    var subKind by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf(SubView.Lyrics) }
    var drag by remember { mutableFloatStateOf(0f) }
    // 0 = Main, 1 = sub-view; follows the finger on a vertical swipe and springs to whichever end it settles on.
    var subT by remember { mutableFloatStateOf(if (subOpen) 1f else 0f) }
    val slotTravel = remember { FloatArray(1) { 1f } }
    var closeAllowed by remember { mutableStateOf(true) }
    var settleJob by remember { mutableStateOf<Job?>(null) }
    val density = LocalDensity.current
    val animationsOn = remember {
        android.provider.Settings.Global.getFloat(context.contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
    }
    fun settleSub(open: Boolean, velocityPx: Float) {
        settleJob?.cancel()
        subOpen = open
        if (!animationsOn) { subT = if (open) 1f else 0f; return }
        settleJob = scope.launch {
            animate(
                subT, if (open) 1f else 0f, -velocityPx / slotTravel[0].coerceAtLeast(1f),
                spring(dampingRatio = 0.85f, stiffness = Spring.StiffnessMediumLow),
            ) { v, _ -> subT = v }
        }
    }
    // The bottom labels are the only switch. Tapping the other label opens or swaps; tapping the active one returns.
    fun tapLabel(kind: SubView) {
        if (!subOpen) { subKind = kind; settleSub(true, 0f) }
        else if (subKind == kind) settleSub(false, 0f)
        else subKind = kind
    }
    // Where the current gesture began (a rest position), to pick the right threshold when the finger lets go.
    var gestureStartOpen by remember { mutableStateOf(false) }
    fun release(velocityPx: Float) = with(density) {
        settleSub(settleSubOpen(gestureStartOpen, subT, slotTravel[0].toDp().value, velocityPx.toDp().value), velocityPx)
    }
    fun pan(delta: Float) {
        settleJob?.cancel()
        val p = applyPan(drag, subT, delta, slotTravel[0], closeAllowed)
        drag = p.sheet; subT = p.sub
    }
    // Both sub-view lists share this: they scroll themselves; only what they cannot use (a down-drag that began at
    // their top, or any drag while the art is part-way) moves the sheet. Momentum never pulls the art back.
    val probe = remember { ScrollProbe() }
    val subNested = remember {
        object : NestedScrollConnection {
            var inGesture = false
            var startedAtTop = true
            override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                if (source == NestedScrollSource.UserInput && !inGesture) {
                    inGesture = true
                    startedAtTop = probe.atTop()
                    gestureStartOpen = subT >= 0.999f
                }
                if (subT > 0.001f && subT < 0.999f) { closeAllowed = false; pan(available.y); return Offset(0f, available.y) }
                return Offset.Zero
            }
            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (pullsArtBack(source == NestedScrollSource.UserInput, available.y, subT, startedAtTop)) {
                    closeAllowed = false; pan(available.y); return Offset(0f, available.y)
                }
                return Offset.Zero
            }
            override suspend fun onPreFling(available: Velocity): Velocity {
                inGesture = false
                if (subT > 0.001f && subT < 0.999f) { release(available.y); return available }
                return Velocity.Zero
            }
            override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
                inGesture = false
                return Velocity.Zero
            }
        }
    }
    var closing by remember { mutableStateOf(false) }
    val flick = with(LocalDensity.current) { 1200.dp.toPx() }
    // Back returns to Main before MainShell closes Now Playing.
    BackHandler(subOpen) { settleSub(false, 0f) }
    // The screen stays on while synced lyrics play in the Lyrics sub-view.
    var lyricsSynced by remember { mutableStateOf(false) }
    val keepOn = subOpen && subKind == SubView.Lyrics && s.playing && lyricsSynced
    val view = LocalView.current
    DisposableEffect(keepOn) {
        view.keepScreenOn = keepOn
        onDispose { view.keepScreenOn = false }
    }
    val isDj = s.mediaId?.startsWith("dj:") == true
    BoxWithConstraints(Modifier.fillMaxSize()) {
    val height = constraints.maxHeight.toFloat().coerceAtLeast(1f)
    // It's an overlay over the page you came from: a dimming scrim that clears as the sheet slides down.
    Box(Modifier.fillMaxSize().background(ScrimBase.copy(alpha = ScrimAlpha * (1f - drag / height).coerceIn(0f, 1f))))
    Box(
        Modifier.fillMaxSize()
            .offset { IntOffset(0, drag.roundToInt()) }
            .clip(RoundedCornerShape(topStart = if (drag > 0f) 16.dp else 0.dp, topEnd = if (drag > 0f) 16.dp else 0.dp))
            .background(Background)
            .statusBarsPadding()
            .navigationBarsPadding()
            .draggable(
                rememberDraggableState { delta -> if (!closing) pan(delta) },
                Orientation.Vertical,
                onDragStarted = { closeAllowed = subT < 0.01f; gestureStartOpen = subT >= 0.999f },
                onDragStopped = { velocity ->
                    if (drag <= 0f && subT > 0f && subT < 1f) {
                        release(velocity)
                    } else if (drag <= 0f && velocity < 0f && subT == 0f) {
                        release(velocity)
                    } else if (drag > height / 4 || velocity > flick) {
                        closing = true
                        scope.launch { animate(drag, height, animationSpec = tween(Motion.EXIT, easing = Motion.Exit)) { v, _ -> drag = v }; onClose() }
                    } else {
                        scope.launch { animate(drag, 0f, animationSpec = tween(Motion.STANDARD, easing = Motion.Standard)) { v, _ -> drag = v } }
                    }
                },
            )
            .padding(start = 24.dp, end = 24.dp, top = 12.dp, bottom = 20.dp),
    ) {
    Column(Modifier.fillMaxSize()) {
        // Header (44 dp). Cover mode: close, "Playing from ...", more. Lyrics mode: the cover shrinks into a 40 dp
        // thumbnail beside the title and artist; tapping it goes back to the cover.
        Row(Modifier.fillMaxWidth().height(44.dp), verticalAlignment = Alignment.CenterVertically) {
            StereoIconButton(StereoIcons.ChevronDown, "Close Now Playing", onClose, size = 44.dp)
            Box(Modifier.weight(1f).fillMaxHeight()) {
                Column(
                    Modifier.align(Alignment.Center).graphicsLayer { alpha = (1f - 2.5f * subT).coerceIn(0f, 1f) }.then(
                        if (s.albumId != null && !subOpen && subT < 0.5f) Modifier.clickable(onClickLabel = "Open album") { onAlbum(s.albumId!!) } else Modifier,
                    ),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    val (label, name) = when (val src = s.source) {
                        is PlaySource.Playlist -> "Playing from playlist" to src.name
                        is PlaySource.Mix -> "Playing from mix" to src.name
                        is PlaySource.Radio -> "Playing from radio" to src.name
                        is PlaySource.Artist -> "Playing from artist" to src.name
                        PlaySource.Search -> "Playing from search" to ""
                        PlaySource.Album -> "Playing from album" to s.album.orEmpty()
                    }
                    Text(label.uppercase(), fontSize = 11.sp, letterSpacing = 0.08.em, color = TextMuted)
                    Text(name, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = TextPrimary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                if (subT > 0.55f) {
                    val thumbA = ((subT - 0.55f) / 0.45f).coerceIn(0f, 1f)
                    Row(
                        Modifier.fillMaxSize().padding(start = 8.dp).graphicsLayer { alpha = thumbA }
                            .clickable(enabled = subOpen, onClickLabel = "Show cover") { settleSub(false, 0f) },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(
                            Modifier.size(40.dp).graphicsLayer { val k = 0.82f + 0.18f * thumbA; scaleX = k; scaleY = k }
                                .clip(RoundedCornerShape(6.dp)),
                        ) {
                            val djOn = isDj
                            if (djOn) Box(Modifier.fillMaxSize().background(Raised)) else CoverImage(s.coverArt, Modifier.fillMaxSize(), sizePx = 200, radius = 0.dp)
                        }
                        Column(Modifier.padding(start = 8.dp).weight(1f), verticalArrangement = Arrangement.Center) {
                            Text(s.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = TextPrimary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(s.artist, style = MaterialTheme.typography.bodyMedium, color = TextSecondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
            var menu by remember { mutableStateOf(false) }
            var sleepPage by remember { mutableStateOf(false) }
            Box {
                StereoIconButton(StereoIcons.More, "More options", { sleepPage = false; menu = true }, tint = TextSecondary, size = 44.dp)
                DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = Raised) {
                    if (!sleepPage) {
                        if (s.mediaId != null && !s.mediaId!!.startsWith("dj:")) DropdownMenuItem(text = { Text("Add to playlist") }, onClick = { menu = false; adding = true })
                        if (s.albumId != null) DropdownMenuItem(text = { Text("Go to album") }, onClick = { menu = false; onAlbum(s.albumId!!) })
                        if (s.mediaId?.startsWith("dj:") != true && s.artist.isNotBlank()) DropdownMenuItem(text = { Text("Go to artist") }, onClick = {
                            menu = false
                            scope.launch {
                                val id = s.artistId ?: findArtistId(container, s.artist)
                                if (id != null) onArtist(id)
                                else android.widget.Toast.makeText(context, "Couldn't find that artist", android.widget.Toast.LENGTH_SHORT).show()
                            }
                        })
                        DropdownMenuItem(
                            text = { Text(if (sleep.active) "Sleep timer · ${SleepTimerText.status(sleep, SystemClock.elapsedRealtime())}" else "Sleep timer") },
                            onClick = { sleepPage = true },
                        )
                    } else {
                        SleepChoice.entries.forEach { choice ->
                            val on = (choice == SleepChoice.END_OF_SONG && sleep.endOfSong)
                            DropdownMenuItem(
                                text = { Text(choice.label, color = if (on) AccentText else TextPrimary) },
                                onClick = {
                                    menu = false
                                    playback.setSleepTimer(choice)
                                    android.widget.Toast.makeText(context, SleepTimerText.set(choice), android.widget.Toast.LENGTH_SHORT).show()
                                },
                            )
                        }
                        if (sleep.active) DropdownMenuItem(text = { Text(SleepTimerText.TURN_OFF) }, onClick = {
                            menu = false
                            playback.setSleepTimer(null)
                            android.widget.Toast.makeText(context, SleepTimerText.OFF, android.widget.Toast.LENGTH_SHORT).show()
                        })
                    }
                }
            }
        }

        // The area above the controls is the only part that changes between the three views.
        NowPlayingTop(
            t = subT, travelOut = slotTravel, modifier = Modifier.fillMaxWidth().weight(1f),
            coverSlot = {
                val skipMod = if (subT <= 0f && !subOpen) Modifier.swipeToSkip(onNext = playback::next, onPrevious = playback::previous) else Modifier
                val r8 = with(LocalDensity.current) { 8.dp.toPx() }
                Box(
                    Modifier.fillMaxSize()
                        .graphicsLayer {
                            val t = subT
                            val scale = 1f - 0.8f * t
                            transformOrigin = TransformOrigin(0.5f, 0f)
                            scaleX = scale; scaleY = scale
                            translationY = -38.dp.toPx() * t
                            alpha = (1f - Math.pow((t / 0.6f).toDouble(), 1.6).toFloat()).coerceIn(0f, 1f)
                            clip = true
                            shape = RoundedCornerShape(size = r8 / scale)
                        }
                        .then(skipMod),
                ) {
                    val djText = s.mediaId?.takeIf { it.startsWith("dj:") }?.let { radio.djTexts[it] ?: "" }
                    if (djText != null) DjBreakPanel(djText, Modifier.fillMaxSize())
                    else CoverImage(s.coverArt, Modifier.fillMaxSize(), sizePx = 1000, radius = 0.dp)
                }
            },
            titleRow = {
                Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(0.dp)) {
                        // One line each; long names scroll instead of wrapping and pushing the controls down.
                        key(s.mediaId) {
                            Text(
                                s.title, style = MaterialTheme.typography.headlineSmall.copy(fontSize = 22.sp, fontWeight = FontWeight.Bold),
                                color = TextPrimary, maxLines = 1, modifier = Modifier.basicMarquee(initialDelayMillis = 1500),
                            )
                            // The artist opens that artist's page (by id, else looked up by name). Radio DJ breaks and unnamed artists don't link.
                            val linkable = s.mediaId?.startsWith("dj:") != true && s.artist.isNotBlank()
                            Box(
                                Modifier.fillMaxWidth().heightIn(min = 44.dp).then(
                                    if (linkable) Modifier.clickable(onClickLabel = "Open artist", role = Role.Button) {
                                        scope.launch {
                                            val id = s.artistId ?: findArtistId(container, s.artist)
                                            if (id != null) onArtist(id)
                                            else android.widget.Toast.makeText(context, "Couldn't find that artist", android.widget.Toast.LENGTH_SHORT).show()
                                        }
                                    } else Modifier,
                                ),
                                contentAlignment = Alignment.CenterStart,
                            ) {
                                Text(
                                    s.artist, style = MaterialTheme.typography.titleMedium, color = TextSecondary, maxLines = 1,
                                    modifier = Modifier.basicMarquee(initialDelayMillis = 1500),
                                )
                            }
                        }
                    }
                    if (!isDj) StereoIconButton(
                        if (s.starred) StereoIcons.HeartFilled else StereoIcons.Heart,
                        if (s.starred) "Remove favourite" else "Favourite",
                        onClick = {
                            val id = s.mediaId ?: return@StereoIconButton
                            val want = !s.starred
                            playback.setStarred(id, want)
                            scope.launch {
                                try {
                                    val client = container.client() ?: throw IOException("signed out")
                                    if (want) client.star(id) else client.unstar(id)
                                } catch (e: Exception) {
                                    if (e is kotlinx.coroutines.CancellationException) throw e
                                    playback.setStarred(id, !want)
                                }
                            }
                        },
                        tint = if (s.starred) AccentText else TextSecondary,
                    )
                }
            },
            sub = {
                Box(Modifier.fillMaxSize()) {
                    Crossfade(subKind, animationSpec = if (animationsOn) tween(Motion.STANDARD) else tween(0), label = "subView") { kind ->
                        when (kind) {
                            SubView.Lyrics -> LyricsView(
                                songId = s.mediaId, title = s.title, artist = s.artist, album = s.album, durationMs = s.durationMs,
                                isDj = isDj, positionMs = position,
                                onSeek = { pendingSeek = it; playback.seekTo(it) },
                                modifier = Modifier.fillMaxSize().nestedScroll(subNested),
                                onSyncedChange = { lyricsSynced = it },
                                probe = probe,
                            )
                            SubView.Queue -> QueueList(Modifier.fillMaxSize(), nested = subNested, probe = probe)
                        }
                    }
                }
            },
        )

        // The controls: identical in all three views, they never move.
        Column(Modifier.padding(top = 12.dp)) {
            SeekBar(position, s.durationMs, onSeek = {
                pendingSeek = it
                playback.seekTo(it)
            })
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(TimeFormat.clock(position), fontSize = 14.sp, color = TextMuted)
                Text(s.formatLine.ifEmpty { formatQuality(s.suffix, s.samplingRate, s.bitRate) }, fontSize = 14.sp, color = TextMuted)
                Text(TimeFormat.clock(s.durationMs), fontSize = 14.sp, color = TextMuted)
            }
        }

        Row(Modifier.fillMaxWidth().padding(top = 16.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            StereoIconButton(StereoIcons.Shuffle, if (s.shuffle) "Shuffle on" else "Shuffle off", playback::toggleShuffle, tint = if (s.shuffle) AccentText else TextSecondary)
            StereoIconButton(StereoIcons.Previous, "Previous track", playback::previous, tint = TextPrimary, size = 48.dp, iconSize = 28.dp)
            Box(
                Modifier.size(56.dp).clip(CircleShape).background(TextPrimary)
                    .clickable(onClickLabel = if (s.playing) "Pause" else "Play", role = Role.Button, onClick = playback::togglePlayPause),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    if (s.playing) StereoIcons.Pause else StereoIcons.Play,
                    contentDescription = if (s.playing) "Pause" else "Play",
                    tint = Background,
                    modifier = Modifier.size(24.dp),
                )
            }
            StereoIconButton(StereoIcons.Next, "Next track", playback::next, tint = TextPrimary, size = 48.dp, iconSize = 28.dp)
            val repeatLabel = when (s.repeatMode) {
                Player.REPEAT_MODE_ONE -> "Repeat one"
                Player.REPEAT_MODE_ALL -> "Repeat all"
                else -> "Repeat off"
            }
            Box(contentAlignment = Alignment.Center) {
                StereoIconButton(StereoIcons.Repeat, repeatLabel, playback::cycleRepeat, tint = if (s.repeatMode == Player.REPEAT_MODE_OFF) TextSecondary else AccentText)
                if (s.repeatMode == Player.REPEAT_MODE_ONE) {
                    Text("1", fontSize = 9.sp, fontWeight = FontWeight.Bold, color = AccentText)
                }
            }
        }

        // Bottom row: Lyrics (left), the sleep timer status (middle, when one runs), Queue (right).
        Row(Modifier.fillMaxWidth().padding(top = 14.dp).heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
            BottomLabel("Lyrics", active = subOpen && subKind == SubView.Lyrics) { tapLabel(SubView.Lyrics) }
            Box(Modifier.weight(1f).padding(horizontal = 4.dp), contentAlignment = Alignment.Center) {
                if (sleep.active) key(tick) {
                    Text(SleepTimerText.status(sleep, SystemClock.elapsedRealtime()), fontSize = 13.sp, color = AccentText, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            BottomLabel("Queue", active = subOpen && subKind == SubView.Queue) { tapLabel(SubView.Queue) }
        }
    }
    }
    }
}

/** Which sub-view the bottom labels open. */
enum class SubView { Lyrics, Queue }

private fun lerpF(a: Float, b: Float, t: Float) = a + (b - a) * t

/** A plain text label: secondary colour, accent while its sub-view is the one showing. 44 dp tall, flush to the screen padding. */
@Composable
private fun BottomLabel(label: String, active: Boolean, onClick: () -> Unit) {
    val color by androidx.compose.animation.animateColorAsState(if (active) AccentText else TextSecondary, tween(Motion.QUICK), label = "labelColor")
    Box(
        Modifier.heightIn(min = 44.dp).clickable(onClickLabel = if (active) "Back to cover" else "Open $label", role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Text(label, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = color) }
}

/** The library artist whose name is exactly [name] (ignoring case), or null: used when a queue entry has no artist id. */
private suspend fun findArtistId(container: dev.dickey.stereo.AppContainer, name: String): String? = try {
    val client = container.awaitClient()
    client?.search3(name, artistCount = 10, albumCount = 0, songCount = 0)?.artist?.firstOrNull { it.name.equals(name, ignoreCase = true) }?.id
} catch (e: Exception) {
    if (e is kotlinx.coroutines.CancellationException) throw e
    null
}

/** Stands in for the cover while a radio DJ break plays (design: DJBreak). */
@Composable
private fun DjBreakPanel(text: String, modifier: Modifier = Modifier) {
    val bars = listOf(18, 30, 46, 62, 40, 54, 70, 48, 34, 58, 66, 38, 26, 44, 20)
    Column(
        modifier.clip(RoundedCornerShape(12.dp))
            .background(androidx.compose.ui.graphics.Brush.radialGradient(listOf(AccentDim, Raised)))
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically, modifier = Modifier.height(70.dp)) {
            bars.forEach { h -> Box(Modifier.width(6.dp).height(h.dp).clip(RoundedCornerShape(3.dp)).background(Accent)) }
        }
        Text("DJ BREAK", fontSize = 11.sp, fontWeight = FontWeight.Bold, letterSpacing = 0.14.em, color = AccentText)
        if (text.isNotEmpty()) Text("\u201C$text\u201D", fontSize = 18.sp, lineHeight = 27.sp, color = TextPrimary, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
    }
}

/**
 * The area between the header and the controls. [t] 0 = Main (cover + title row), 1 = a sub-view (its list fills it).
 * The cover is drawn by [coverSlot] and fades and scales towards top centre; nothing slides sideways.
 */
@Composable
private fun NowPlayingTop(
    t: Float, travelOut: FloatArray, modifier: Modifier,
    coverSlot: @Composable () -> Unit, titleRow: @Composable () -> Unit, sub: @Composable () -> Unit,
) {
    val density = LocalDensity.current
    // The title row is only composed near Main; remember its height so the cover keeps its size while it is away.
    val titleHeight = remember { IntArray(1) }
    Layout(
        content = {
            Box(Modifier.layoutId("cover")) { coverSlot() }
            if (t < 0.4f) Box(Modifier.layoutId("title").graphicsLayer { alpha = (1f - 2.5f * t).coerceIn(0f, 1f) }) { titleRow() }
            if (t > 0f) Box(
                Modifier.layoutId("sub").graphicsLayer {
                    alpha = ((t - 0.3f) / 0.7f).coerceIn(0f, 1f)
                    translationY = (1f - t) * 24.dp.toPx()
                },
            ) { sub() }
        },
        modifier = modifier,
    ) { measurables, c ->
        val w = c.maxWidth
        val maxH = if (c.hasBoundedHeight) c.maxHeight else w
        val top = with(density) { 30.dp.roundToPx() }
        val gap = with(density) { 20.dp.roundToPx() }
        val pad = with(density) { 12.dp.roundToPx() }
        // A little over half the area of finger travel is a full change: a normal upward thumb swipe gets all the way.
        travelOut[0] = (maxH * 0.55f).coerceAtLeast(1f)
        val titleP = measurables.firstOrNull { it.layoutId == "title" }?.measure(Constraints(0, w, 0, maxH))
        if (titleP != null) titleHeight[0] = titleP.height
        val side = minOf(w, maxH - top - gap - titleHeight[0]).coerceAtLeast(0)
        val coverP = measurables.first { it.layoutId == "cover" }.measure(Constraints.fixed(side, side))
        val subP = measurables.firstOrNull { it.layoutId == "sub" }?.measure(Constraints.fixed(w, (maxH - pad).coerceAtLeast(0)))
        layout(w, maxH) {
            coverP.placeRelative((w - side) / 2, top)
            titleP?.placeRelative(0, top + side + gap)
            subP?.placeRelative(0, pad)
        }
    }
}
