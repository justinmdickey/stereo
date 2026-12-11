package dev.dickey.stereo.ui.components
import androidx.compose.animation.core.tween
import dev.dickey.stereo.ui.theme.Motion

import androidx.compose.animation.core.animate
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.IntOffset
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Swipe left for the next song, right for the previous one. The content follows the finger; past a quarter of its
 * width (or on a quick fling) it slides off and comes back for the new song, otherwise it springs back.
 */
fun Modifier.swipeToSkip(onNext: () -> Unit, onPrevious: () -> Unit): Modifier = composed {
    val scope = rememberCoroutineScope()
    var width by remember { mutableIntStateOf(1) }
    var drag by remember { mutableFloatStateOf(0f) }
    this
        .onSizeChanged { width = it.width.coerceAtLeast(1) }
        .offset { IntOffset(drag.roundToInt(), 0) }
        .graphicsLayer { alpha = 1f - (abs(drag) / width).coerceIn(0f, 0.6f) }
        .draggable(
            orientation = Orientation.Horizontal,
            state = rememberDraggableState { drag += it },
            onDragStopped = { velocity ->
                val goNext = drag < -width / 4f || velocity < -1500f
                val goPrev = drag > width / 4f || velocity > 1500f
                scope.launch {
                    if (goNext || goPrev) {
                        animate(drag, if (goNext) -width.toFloat() else width.toFloat(), animationSpec = tween(Motion.EXIT, easing = Motion.Exit)) { v, _ -> drag = v }
                        if (goNext) onNext() else onPrevious()
                        drag = if (goNext) width * 0.3f else -width * 0.3f
                    }
                    animate(drag, 0f, animationSpec = tween(Motion.STANDARD, easing = Motion.Enter)) { v, _ -> drag = v }
                }
            },
        )
}
