package dev.dickey.stereo.ui.queue

import dev.dickey.stereo.ui.theme.Surface
import dev.dickey.stereo.ui.components.groupItem
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import dev.dickey.stereo.ui.components.QuietButton
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.data.TimeFormat
import dev.dickey.stereo.playback.PlaybackController.UpNextItem
import dev.dickey.stereo.playback.QueueOps
import dev.dickey.stereo.ui.components.SongThumb
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Error
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/** Every row is this high (48 dp cover + 8 dp above and below), so drag distances map straight to row counts. */
private val RowHeight = 64.dp

/** Rows above the first upcoming song in the list: the caption line. */
private const val HEADER_ITEMS = 1

/**
 * The Queue sub-view of Now Playing: the player's queue. A caption line (count, length, Clear), then what is coming (the current song is in the header). Drag the handle to reorder, swipe a row
 * away to remove it (Undo in a snackbar), Clear empties what is coming and keeps the current song playing (Undo too).
 * Behaves like the desktop's Queue tab and says the same things. [nested] is the pane's shared nested-scroll connection;
 * [probe] learns whether the list is at its top.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QueueList(modifier: Modifier = Modifier, nested: androidx.compose.ui.input.nestedscroll.NestedScrollConnection? = null, probe: dev.dickey.stereo.ui.nowplaying.ScrollProbe? = null) {
    val playback = LocalContainer.current.playback
    val s by playback.state.collectAsState()
    val version by playback.queueVersion.collectAsState()
    // A queue edit is applied in the player a moment before the controller's copy catches up; hold the last list so the
    // screen never flashes empty in between.
    val kept = remember { arrayOf<List<UpNextItem>>(emptyList()) }
    val fresh = remember(version, s.mediaId, s.shuffle) { playback.upNext() }
    val items = if (fresh.isEmpty() && s.hasMedia) kept[0] else fresh
    kept[0] = items
    val current = items.firstOrNull()
    val upcoming = items.drop(1)
    val editable = playback.queueEditable

    val snack = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    fun showUndo(text: String, onUndo: () -> Unit) {
        scope.launch {
            snack.currentSnackbarData?.dismiss()
            if (snack.showSnackbar(text, actionLabel = "Undo", duration = SnackbarDuration.Long) == SnackbarResult.ActionPerformed) onUndo()
        }
    }

    val listState = rememberLazyListState()
    androidx.compose.runtime.DisposableEffect(probe, listState) {
        val f = { listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset == 0 }
        probe?.atTop = f
        onDispose { if (probe?.atTop === f) probe.atTop = { true } }
    }
    val rowPx = with(LocalDensity.current) { RowHeight.toPx() }
    // Reordering: the dragged row follows the finger, the rows it passes slide out of its way, and the move is made
    // in the player once, when the finger lets go.
    var dragging by remember { mutableIntStateOf(-1) }
    var dragOffset by remember { mutableFloatStateOf(0f) }
    fun targetOf(): Int = if (dragging < 0) -1 else (dragging + (dragOffset / rowPx).roundToInt()).coerceIn(0, (upcoming.size - 1).coerceAtLeast(0))
    LaunchedEffect(dragging) {
        // Held near the top or bottom edge of the list: scroll it, and keep the row under the finger.
        if (dragging < 0) return@LaunchedEffect
        while (true) {
            delay(16)
            val info = listState.layoutInfo
            val row = info.visibleItemsInfo.firstOrNull { it.index == HEADER_ITEMS + dragging } ?: continue
            val centre = row.offset + row.size / 2f + dragOffset
            val edge = rowPx * 0.9f
            val dy = when {
                centre < info.viewportStartOffset + edge -> -16f
                centre > info.viewportEndOffset - edge -> 16f
                else -> 0f
            }
            if (dy != 0f) dragOffset += listState.scrollBy(dy)
        }
    }

    Column(modifier.fillMaxSize()) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (current == null) {
                Text(
                    "Play an album or add songs from their menu.", color = TextSecondary, fontSize = 14.sp,
                    modifier = Modifier.padding(vertical = 24.dp),
                )
            } else {
                val occurrences = HashMap<String, Int>()
                val keys = upcoming.map { val n = occurrences.merge(it.entry.id, 1, Int::plus)!!; "${it.entry.id}#$n" }
                LazyColumn(Modifier.fillMaxSize().then(if (nested != null) Modifier.nestedScroll(nested) else Modifier), state = listState, contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 24.dp)) {
                    item(key = "caption") {
                        Row(Modifier.fillMaxWidth().height(44.dp).padding(end = 0.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(QueueOps.summary(items.size, items.sumOf { (it.entry.durationSec ?: 0).toLong() }), fontSize = 14.sp, color = TextMuted, modifier = Modifier.weight(1f))
                            if (editable && upcoming.isNotEmpty()) {
                                QuietButton(onClick = {
                                    val removed = playback.clearUpcoming()
                                    if (removed.isNotEmpty()) showUndo(QueueOps.clearedMessage(removed.size)) { playback.restoreUpcoming(removed) }
                                }) { Text("Clear", color = AccentText, fontSize = 15.sp, fontWeight = FontWeight.SemiBold) }
                            }
                        }
                    }
                    if (upcoming.isEmpty()) item(key = "empty") {
                        Text(
                            if (editable) "Nothing queued. Use Play next or Add to queue on a song." else "The radio picks what plays next.",
                            color = TextSecondary, fontSize = 14.sp, modifier = Modifier.padding(vertical = 8.dp),
                        )
                    }
                    itemsIndexed(upcoming, key = { i, _ -> keys[i] }) { index, item ->
                        val target = targetOf()
                        val shift = when {
                            index == dragging -> dragOffset
                            dragging in 0 until target && index in (dragging + 1)..target -> -rowPx
                            dragging > target && target >= 0 && index in target until dragging -> rowPx
                            else -> 0f
                        }
                        UpcomingRow(
                            item, editable = editable, index = index, count = upcoming.size, shift = shift, lifted = index == dragging, swipeEnabled = dragging < 0,
                            onPlay = { playback.playUpcoming(index) },
                            onRemove = {
                                playback.removeUpcoming(index)?.let { r ->
                                    showUndo(QueueOps.removedMessage(item.entry.title)) { playback.restoreRemoved(r) }
                                }
                            },
                            onDragStart = { dragging = index; dragOffset = 0f },
                            onDrag = { dragOffset += it },
                            onDragEnd = {
                                val from = dragging
                                val to = targetOf()
                                dragging = -1; dragOffset = 0f
                                if (from >= 0 && to != from) playback.moveUpcoming(from, to)
                            },
                            onDragCancel = { dragging = -1; dragOffset = 0f },
                        )
                    }
                }
            }
            SnackbarHost(snack, Modifier.align(Alignment.BottomCenter).padding(8.dp)) { data ->
                Snackbar(data, containerColor = Raised, contentColor = TextPrimary, actionColor = AccentText)
            }
        }
    }
}

/** Cover, title over artist, duration. */
@Composable
private fun SongLine(item: UpNextItem, accent: Boolean, modifier: Modifier = Modifier) {
    val e = item.entry
    SongThumb(e.coverArt)
    Column(modifier.padding(horizontal = 12.dp)) {
        Text(e.title, maxLines = 1, overflow = TextOverflow.Ellipsis, color = if (accent) AccentText else TextPrimary)
        Text(e.artist, maxLines = 1, overflow = TextOverflow.Ellipsis, color = TextSecondary, fontSize = 14.sp)
    }
    e.durationSec?.let { Text(TimeFormat.clock(it * 1000L), color = TextSecondary, fontSize = 14.sp) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun UpcomingRow(
    item: UpNextItem,
    editable: Boolean,
    index: Int,
    count: Int,
    shift: Float,
    lifted: Boolean,
    swipeEnabled: Boolean,
    onPlay: () -> Unit,
    onRemove: () -> Unit,
    onDragStart: () -> Unit,
    onDrag: (Float) -> Unit,
    onDragEnd: () -> Unit,
    onDragCancel: () -> Unit,
) {
    val state = rememberSwipeToDismissBoxState(confirmValueChange = { v ->
        if (v != SwipeToDismissBoxValue.Settled) { onRemove(); true } else false
    })
    val content: @Composable () -> Unit = {
        Row(
            Modifier.fillMaxWidth().height(RowHeight).groupItem(index, count, if (lifted) Raised else Surface)
                .clickable(onClick = onPlay).padding(start = 8.dp, end = if (editable) 0.dp else 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            SongLine(item, accent = false, Modifier.weight(1f))
            if (editable) {
                val latestStart by androidx.compose.runtime.rememberUpdatedState(onDragStart)
                val latestDrag by androidx.compose.runtime.rememberUpdatedState(onDrag)
                val latestEnd by androidx.compose.runtime.rememberUpdatedState(onDragEnd)
                val latestCancel by androidx.compose.runtime.rememberUpdatedState(onDragCancel)
                Box(
                    Modifier.size(48.dp).pointerInput(Unit) {
                        detectDragGestures(
                            onDragStart = { latestStart() },
                            onDrag = { change, amount -> change.consume(); latestDrag(amount.y) },
                            onDragEnd = { latestEnd() },
                            onDragCancel = { latestCancel() },
                        )
                    },
                    contentAlignment = Alignment.Center,
                ) { Icon(StereoIcons.DragHandle, contentDescription = "Reorder ${item.entry.title}", tint = TextSecondary) }
            }
        }
    }
    Box(Modifier.zIndex(if (lifted) 1f else 0f).graphicsLayer { translationY = shift }) {
        if (!editable) content() else SwipeToDismissBox(
            state,
            backgroundContent = {
                Box(Modifier.fillMaxSize().groupItem(index, count).background(Error.copy(alpha = 0.25f)).padding(horizontal = 20.dp)) {
                    val end = state.dismissDirection == SwipeToDismissBoxValue.EndToStart
                    Icon(
                        StereoIcons.Close, contentDescription = null, tint = TextPrimary,
                        modifier = Modifier.align(if (end) Alignment.CenterEnd else Alignment.CenterStart).alpha(if (state.dismissDirection == SwipeToDismissBoxValue.Settled) 0f else 1f),
                    )
                }
            },
            gesturesEnabled = swipeEnabled,
        ) { content() }
    }
}
