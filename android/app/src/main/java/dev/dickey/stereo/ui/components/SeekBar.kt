package dev.dickey.stereo.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.dp
import dev.dickey.stereo.data.TimeFormat
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.Track

/** Seek bar: tap to jump, drag to scrub; [onSeek] fires on release (or tap) with the target in ms. */
@Composable
fun SeekBar(positionMs: Long, durationMs: Long, onSeek: (Long) -> Unit, modifier: Modifier = Modifier) {
    var dragFraction by remember { mutableStateOf<Float?>(null) }
    val duration by rememberUpdatedState(durationMs)
    val seek by rememberUpdatedState(onSeek)
    val shown = dragFraction ?: TimeFormat.progress(positionMs, durationMs)
    Canvas(
        modifier
            .fillMaxWidth()
            .height(32.dp)
            .semantics {
                contentDescription = "Seek bar"
                progressBarRangeInfo = ProgressBarRangeInfo(shown, 0f..1f)
                setProgress { target ->
                    seek((target.coerceIn(0f, 1f) * duration).toLong())
                    true
                }
            }
            .pointerInput(Unit) {
                detectTapGestures { offset ->
                    if (duration > 0) seek(((offset.x / size.width).coerceIn(0f, 1f) * duration).toLong())
                }
            }
            .pointerInput(Unit) {
                detectHorizontalDragGestures(
                    onDragStart = { offset -> dragFraction = (offset.x / size.width).coerceIn(0f, 1f) },
                    onDragEnd = {
                        dragFraction?.let { if (duration > 0) seek((it * duration).toLong()) }
                        dragFraction = null
                    },
                    onDragCancel = { dragFraction = null },
                    onHorizontalDrag = { change, _ -> dragFraction = (change.position.x / size.width).coerceIn(0f, 1f) },
                )
            },
    ) {
        // The chunky Material-style bar from 0.3.3 (Justin liked it), a little slimmer: amber filled part,
        // grey rest, and an upright pill thumb with a small gap either side.
        val barHeight = 10.dp.toPx()
        val thumbW = 4.dp.toPx()
        val thumbH = 24.dp.toPx()
        val gap = 4.dp.toPx()
        val top = (size.height - barHeight) / 2f
        val radius = CornerRadius(barHeight / 2f)
        val x = (size.width * shown).coerceIn(thumbW / 2, size.width - thumbW / 2)
        val activeEnd = x - thumbW / 2 - gap
        val inactiveStart = x + thumbW / 2 + gap
        if (activeEnd > 0f) drawRoundRect(Accent, Offset(0f, top), Size(activeEnd, barHeight), radius)
        if (inactiveStart < size.width) drawRoundRect(Track, Offset(inactiveStart, top), Size(size.width - inactiveStart, barHeight), radius)
        drawRoundRect(Accent, Offset(x - thumbW / 2, (size.height - thumbH) / 2f), Size(thumbW, thumbH), CornerRadius(thumbW / 2))
    }
}
