package dev.dickey.stereo.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.ripple
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Motion
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextSecondary

/**
 * The action row under an album, playlist or mix header: [leading] actions (download, add to playlist) on the left,
 * then the shuffle switch and a round Play button on the right. Shuffle is the listener's standing choice (see
 * PlaybackController.shuffleOn); a dot under the icon shows it is on, as Spotify does.
 */
@Composable
fun PlayControls(onPlay: () -> Unit, modifier: Modifier = Modifier, busy: Boolean = false, leading: @Composable RowScope.() -> Unit = {}) {
    val playback = LocalContainer.current.playback
    val shuffle by playback.shuffleOn.collectAsState()
    val tint by animateColorAsState(if (shuffle) AccentText else TextSecondary, tween(Motion.QUICK), label = "shuffleTint")
    val dot by animateFloatAsState(if (shuffle) 1f else 0f, tween(Motion.QUICK), label = "shuffleDot")
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        leading()
        Spacer(Modifier.weight(1f))
        Box(contentAlignment = Alignment.Center) {
            StereoIconButton(StereoIcons.Shuffle, if (shuffle) "Shuffle on" else "Shuffle off", { playback.setShuffle(!shuffle) }, tint = tint, circle = true)
            Box(Modifier.align(Alignment.BottomCenter).offset(y = (-8).dp).size(4.dp).scale(dot).clip(CircleShape).background(AccentText))
        }
        Spacer(Modifier.width(8.dp))
        val press = remember { MutableInteractionSource() }
        val pressed by press.collectIsPressedAsState()
        val scale by animateFloatAsState(if (pressed) 0.92f else 1f, tween(Motion.QUICK), label = "playPress")
        Box(
            Modifier.size(ActionCircleSize).scale(scale).clip(CircleShape).background(Accent)
                .clickable(press, ripple(), role = Role.Button, onClickLabel = if (shuffle) "Shuffle play" else "Play", onClick = { if (!busy) onPlay() }),
            contentAlignment = Alignment.Center,
        ) {
            if (busy) CircularProgressIndicator(Modifier.size(26.dp), color = OnAccent, strokeWidth = 3.dp)
            else Icon(StereoIcons.Play, contentDescription = if (shuffle) "Shuffle play" else "Play", tint = OnAccent, modifier = Modifier.size(26.dp))
        }
    }
}
