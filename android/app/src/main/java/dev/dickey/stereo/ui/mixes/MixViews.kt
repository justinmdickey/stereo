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
import dev.dickey.stereo.data.genreTitle
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.OnArt
import dev.dickey.stereo.ui.theme.Accent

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
                info.name, color = OnArt, fontSize = (20 * k).sp, fontWeight = FontWeight.Bold, lineHeight = (22 * k).sp,
                maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** What a screen reader says for a mix tile: "Daily Mix 1, Country" for a Daily Mix, else the name. */
fun MixInfo.spokenName() = if (number != null && !tag.isNullOrBlank()) "$name, ${genreTitle(tag)}" else name

/**
 * The Daily Mix cover: the genre is the headline (white, bold, two lines then an ellipsis), the number a small gold
 * accent above it. The tile is not told "Daily Mix N" on screen; screen readers still get it from [spokenName].
 */
@Composable
fun DailyCover(info: MixInfo, size: Dp, modifier: Modifier = Modifier) {
    val k = size.value / 100f
    Box(modifier.size(size).clip(RoundedCornerShape(8.dp)).background(info.swatch.bgColor())) {
        Box(Modifier.size(60.dp * k).offset(x = size - 30.dp * k, y = (-14).dp * k).clip(CircleShape).background(info.swatch.fgColor()))
        Column(Modifier.align(Alignment.BottomStart).padding(start = 8.dp * k, bottom = 8.dp * k, end = 6.dp * k)) {
            info.number?.let { Text(it.toString(), color = Accent, fontSize = (12 * k).coerceIn(11f, 16f).sp, fontWeight = FontWeight.Bold) }
            Text(
                genreTitle(info.tag), color = OnArt, fontSize = (14 * k).coerceIn(13f, 18f).sp, fontWeight = FontWeight.Bold,
                lineHeight = (16 * k).coerceIn(15f, 21f).sp, maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** A mix tile for Home: cover (fills its cell) plus its description, two lines. */
@Composable
fun MixTile(info: MixInfo, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier.clickable(onClickLabel = "Open ${info.spokenName()}", onClick = onClick).semantics(mergeDescendants = true) { contentDescription = "${info.spokenName()}. ${info.description}" },
    ) {
        androidx.compose.foundation.layout.BoxWithConstraints { if (info.number != null) DailyCover(info, maxWidth) else MixCover(info, maxWidth) }
        Text(
            info.description, color = TextMuted, fontSize = 13.sp, lineHeight = 18.sp, maxLines = 2, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = 6.dp), style = MaterialTheme.typography.bodySmall,
        )
    }
}
