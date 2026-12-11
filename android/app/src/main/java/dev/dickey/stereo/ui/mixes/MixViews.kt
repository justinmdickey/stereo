package dev.dickey.stereo.ui.mixes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.data.MixIcon
import dev.dickey.stereo.data.MixInfo
import dev.dickey.stereo.data.Swatch
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary

fun Swatch.bgColor() = Color(bg)
fun Swatch.fgColor() = Color(fg)

fun MixIcon.vector(): ImageVector = when (this) {
    MixIcon.REDISCOVER -> StereoIcons.Rediscover
    MixIcon.DEEP_CUTS -> StereoIcons.DeepCuts
    MixIcon.NEW -> StereoIcons.Sparkle
    MixIcon.REPEAT -> StereoIcons.Repeat
    MixIcon.TIME -> StereoIcons.Clock
    MixIcon.GENRE -> StereoIcons.Sparkle
}

/** The generated mix cover: dark tile, an offset circle, a small amber "STEREO" and the mix name. Scales with [size]. */
@Composable
fun MixCover(info: MixInfo, size: Dp, modifier: Modifier = Modifier) {
    val k = size.value / 148f
    Box(modifier.size(size).clip(RoundedCornerShape(8.dp)).background(info.swatch.bgColor())) {
        Box(
            Modifier.size(96.dp * k).offset(x = size - 76.dp * k, y = (-20).dp * k).clip(CircleShape).background(info.swatch.fgColor()),
        )
        Column(Modifier.align(Alignment.BottomStart).padding(start = 12.dp * k, bottom = 10.dp * k, end = 8.dp * k)) {
            Text("STEREO", color = Accent, fontSize = (10 * k).sp, fontWeight = FontWeight.Bold, letterSpacing = (1.2f * k).sp)
            Text(
                info.name, color = TextPrimary, fontSize = (20 * k).sp, fontWeight = FontWeight.Bold, lineHeight = (22 * k).sp,
                maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** A mix tile for Home: cover (fills its cell) plus its description, two lines. */
@Composable
fun MixTile(info: MixInfo, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier.clickable(onClickLabel = "Open ${info.name}", onClick = onClick).semantics(mergeDescendants = true) { contentDescription = "${info.name}. ${info.description}" },
    ) {
        androidx.compose.foundation.layout.BoxWithConstraints { MixCover(info, maxWidth) }
        Text(
            info.description, color = TextMuted, fontSize = 13.sp, lineHeight = 18.sp, maxLines = 2, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = 6.dp), style = MaterialTheme.typography.bodySmall,
        )
    }
}
