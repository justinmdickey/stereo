package dev.dickey.stereo.ui.requests

import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Warning
import dev.dickey.stereo.ui.theme.Success
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.SubcomposeAsyncImage
import coil3.compose.SubcomposeAsyncImageContent
import dev.dickey.stereo.ui.discover.tintFor
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Raised

/** Remote cover or photo; a tinted letter when there is none or it fails. [round] = an artist's photo. */
@Composable
fun ReqCover(url: String?, name: String, size: Dp, round: Boolean = false, modifier: Modifier = Modifier) {
    val shape = if (round) CircleShape else RoundedCornerShape(6.dp)
    val box = modifier.size(size).clip(shape)
    if (url.isNullOrBlank()) { ReqLetter(name, box); return }
    Box(box.background(Raised)) {
        SubcomposeAsyncImage(
            model = url, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize(),
            error = { ReqLetter(name, Modifier.fillMaxSize()) },
            success = { SubcomposeAsyncImageContent() },
        )
    }
}

@Composable
private fun ReqLetter(name: String, modifier: Modifier) {
    val letter = name.trim().firstOrNull { it.isLetterOrDigit() }?.uppercaseChar()?.toString() ?: "?"
    BoxWithConstraints(modifier.background(tintFor(name)), contentAlignment = Alignment.Center) {
        Text(letter, fontSize = (maxWidth.value * 0.4f).sp, fontWeight = FontWeight.Bold, color = TextPrimary, textAlign = TextAlign.Center)
    }
}

/** What colour a status pill is: accent while downloading, green when ready, warm for problems, muted otherwise. */
enum class PillTone { ACCENT, READY, PROBLEM, MUTED }

fun pillTone(status: String): PillTone = when (status) {
    "downloading" -> PillTone.ACCENT
    "ready" -> PillTone.READY
    "notfound", "failed" -> PillTone.PROBLEM
    else -> PillTone.MUTED
}

@Composable
fun Pill(text: String, tone: PillTone, modifier: Modifier = Modifier) {
    val fg = when (tone) {
        PillTone.ACCENT -> AccentText
        PillTone.READY -> Success
        PillTone.PROBLEM -> Warning
        PillTone.MUTED -> TextSecondary
    }
    Text(
        text, color = fg, fontSize = 12.sp, fontWeight = FontWeight.Medium, maxLines = 1,
        modifier = modifier.clip(RoundedCornerShape(50)).background(fg.copy(alpha = 0.14f)).padding(horizontal = 10.dp, vertical = 3.dp),
    )
}
