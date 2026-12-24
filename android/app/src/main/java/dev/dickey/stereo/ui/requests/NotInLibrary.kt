package dev.dickey.stereo.ui.requests

import dev.dickey.stereo.ui.components.LineButton
import androidx.compose.foundation.layout.Box
import dev.dickey.stereo.ui.components.groupRow
import androidx.compose.foundation.lazy.itemsIndexed
import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.AppContainer
import dev.dickey.stereo.radio.ReqAlbum
import dev.dickey.stereo.radio.ReqArtist
import dev.dickey.stereo.radio.ReqSearchUi
import dev.dickey.stereo.radio.Requests
import dev.dickey.stereo.ui.components.SectionTitle
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.launch

/** True when the "Not in your library" section has something to show (so Search doesn't say "No results"). */
fun ReqSearchUi.visible() = this is ReqSearchUi.Results || this is ReqSearchUi.Failed

/**
 * Search's "Not in your library" section: MusicBrainz artists and albums via Lidarr. Absent when the server has no Lidarr
 * (503), the query is short, or nothing was found. An artist opens its preview; an album's + requests it at once.
 */
fun LazyListScope.notInLibrary(
    ui: ReqSearchUi, requested: Set<String>, onArtist: (String) -> Unit, onAddAlbum: (ReqAlbum) -> Unit, requesting: Set<String>, onRequests: () -> Unit,
) {
    if (!ui.visible()) return
    item(key = "req-head") { SectionTitle(Requests.SECTION) }
    when (ui) {
        is ReqSearchUi.Failed -> item(key = "req-err") { Text(ui.message, color = TextSecondary, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) }
        is ReqSearchUi.Results -> {
            ui.message?.let { m -> item(key = "req-msg") { Text(m, color = TextMuted, fontSize = 13.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) } }
            val n = ui.artists.size + ui.albums.size // one group, artists first
            itemsIndexed(ui.artists, key = { _, it -> "rq-ar-${it.mbid}" }) { i, it -> Box(Modifier.groupRow(i, n)) { ArtistHit(it, requested, onArtist) } }
            itemsIndexed(ui.albums, key = { _, it -> "rq-al-${it.mbid}" }) { i, it -> Box(Modifier.groupRow(ui.artists.size + i, n)) { AlbumHit(it, requested, it.mbid in requesting) { onAddAlbum(it) } } }
        }
        else -> {}
    }
    item(key = "req-foot") {
        Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
            Text(Requests.FOOTNOTE, color = TextMuted, fontSize = 12.sp)
            LineButton("Requests", onRequests, Modifier.padding(top = 4.dp).semantics { contentDescription = "Open Requests" })
        }
    }
}

@Composable
private fun ArtistHit(a: ReqArtist, requested: Set<String>, onArtist: (String) -> Unit) {
    val asked = a.state == "requested" || a.mbid in requested
    Row(Modifier.fillMaxWidth().clickable(onClickLabel = "Preview ${a.name}") { onArtist(a.mbid) }.padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        ReqCover(a.imageUrl, a.name, 48.dp, round = true)
        Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
            Text(a.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val line = Requests.artistLine(a)
            Text(if (line.isEmpty()) "Artist" else "Artist · $line", color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (asked) Pill("Requested", PillTone.ACCENT)
        else IconButton(onClick = { onArtist(a.mbid) }, modifier = Modifier.semantics { contentDescription = "Add ${a.name}" }) {
            Icon(StereoIcons.Plus, contentDescription = null, tint = AccentText)
        }
    }
}

@Composable
private fun AlbumHit(a: ReqAlbum, requested: Set<String>, busy: Boolean, onAdd: () -> Unit) {
    val asked = a.state == "requested" || a.mbid in requested
    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        ReqCover(a.coverUrl, a.title, 48.dp)
        Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
            Text(a.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(Requests.albumLine(a), color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        when {
            asked -> Pill("Requested", PillTone.ACCENT)
            busy -> CircularProgressIndicator(color = AccentText, modifier = Modifier.padding(12.dp).size(20.dp), strokeWidth = 2.dp)
            else -> IconButton(onClick = onAdd, modifier = Modifier.semantics { contentDescription = "Request ${a.title}" }) {
                Icon(StereoIcons.Plus, contentDescription = null, tint = AccentText)
            }
        }
    }
}

/** Sends one album from a search hit ("Just this album"), toasting the result; marks it requested app-wide. */
fun requestAlbumFromSearch(container: AppContainer, context: android.content.Context, album: ReqAlbum, busy: (Boolean) -> Unit) {
    busy(true)
    container.uiScope.launch {
        try {
            container.radioApi.requestAlbumAdd(Requests.albumBody(album, album.artist, album.artistMbid))
            container.requestedMbids.value = container.requestedMbids.value + album.mbid
            Toast.makeText(context, Requests.requestedToast(album.title), Toast.LENGTH_SHORT).show()
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            Toast.makeText(context, Requests.sendError(e), Toast.LENGTH_SHORT).show()
        } finally {
            busy(false)
        }
    }
}
