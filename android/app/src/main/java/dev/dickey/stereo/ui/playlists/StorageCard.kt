package dev.dickey.stereo.ui.playlists

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.download.DownloadPolicy
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.MiniPlayerRadius
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track

/** "On this phone · 6.2 GB of 54 GB", a thin accent bar, "412 songs downloaded". The total is what is used plus what is still free. */
@Composable
fun StorageCard(modifier: Modifier = Modifier) {
    val downloads = LocalContainer.current.downloads
    val stats by downloads.stats.collectAsState()
    val free by produceState(0L, stats) { value = downloads.freeBytes() }
    Column(modifier.fillMaxWidth().clip(RoundedCornerShape(MiniPlayerRadius)).background(Raised).padding(14.dp)) {
        Row {
            Text("On this phone", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            Text("${DownloadPolicy.bytes(stats.bytes)} of ${DownloadPolicy.bytes(stats.bytes + free)}", color = TextSecondary, style = MaterialTheme.typography.bodyMedium)
        }
        Box(Modifier.padding(vertical = 10.dp).fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)).background(Track)) {
            Box(Modifier.fillMaxWidth(DownloadPolicy.usedFraction(stats.bytes, free)).fillMaxHeight().background(Accent))
        }
        Text(
            "${stats.songs} song" + (if (stats.songs == 1) "" else "s") + " downloaded",
            color = TextSecondary, style = MaterialTheme.typography.bodySmall,
        )
    }
}
