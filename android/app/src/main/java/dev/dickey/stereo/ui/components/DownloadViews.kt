package dev.dickey.stereo.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.draw.clip
import dev.dickey.stereo.ui.theme.Raised
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.dickey.stereo.R
import dev.dickey.stereo.download.PinStatus
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track

/** Download switch for a playlist or album: grey arrow (off), accent ring (downloading), accent check (on the phone). */
@Composable
fun DownloadToggle(status: PinStatus, onClick: () -> Unit, modifier: Modifier = Modifier, size: Dp = 48.dp, circle: Boolean = false) {
    val label = when (status) {
        PinStatus.None -> "Download for offline"
        is PinStatus.Syncing -> "Downloading, tap to cancel"
        PinStatus.Done -> "Downloaded, tap to remove"
    }
    IconButton(onClick = onClick, modifier = (if (circle) modifier.size(ActionCircleSize).clip(CircleShape).background(Raised) else modifier.size(size)).semantics { contentDescription = label }) {
        when (status) {
            PinStatus.None -> Icon(painterResource(R.drawable.ic_download), contentDescription = null, tint = TextSecondary)
            PinStatus.Done -> Icon(painterResource(R.drawable.ic_download_done), contentDescription = null, tint = AccentText)
            is PinStatus.Syncing -> Box(contentAlignment = Alignment.Center) {
                if (status.total > 0) {
                    CircularProgressIndicator(
                        progress = { status.have.toFloat() / status.total }, modifier = Modifier.size(22.dp),
                        color = AccentText, trackColor = Track, strokeWidth = 2.dp,
                    )
                } else {
                    CircularProgressIndicator(Modifier.size(22.dp), color = AccentText, strokeWidth = 2.dp)
                }
            }
        }
    }
}

/** Small accent check shown on a track row whose file is on the phone. */
@Composable
fun DownloadedMark(modifier: Modifier = Modifier) {
    Icon(
        painterResource(R.drawable.ic_download_done), contentDescription = "Downloaded",
        modifier = modifier.size(14.dp), tint = AccentText,
    )
}
