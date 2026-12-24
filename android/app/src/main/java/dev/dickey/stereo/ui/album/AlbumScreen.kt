package dev.dickey.stereo.ui.album

import dev.dickey.stereo.ui.components.groupRow
import dev.dickey.stereo.ui.theme.StereoIcons
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.foundation.layout.Box
import dev.dickey.stereo.ui.components.PlayControls
import dev.dickey.stereo.ui.components.AddAllMenuButton
import dev.dickey.stereo.ui.components.SelectionBar
import dev.dickey.stereo.ui.components.StarKind
import dev.dickey.stereo.ui.components.SongRow
import dev.dickey.stereo.ui.components.rememberSongSelection
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.R
import dev.dickey.stereo.api.Album
import dev.dickey.stereo.data.LoadViewModel
import dev.dickey.stereo.data.QueueMapper
import dev.dickey.stereo.data.TimeFormat
import dev.dickey.stereo.data.subtitle
import dev.dickey.stereo.download.DownloadPolicy
import dev.dickey.stereo.download.Pin
import dev.dickey.stereo.download.withOfflineFallback
import dev.dickey.stereo.ui.components.DownloadToggle
import dev.dickey.stereo.ui.components.DownloadedMark
import kotlinx.coroutines.launch
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.LoadView
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary

@Composable
fun AlbumScreen(albumId: String, onArtist: (String) -> Unit = {}) {
    val container = LocalContainer.current
    val vm = viewModel<LoadViewModel<Album>>(key = "album:$albumId:${container.accountKey()}") {
        LoadViewModel {
            withOfflineFallback(
                offline = { container.downloads.offline.album(albumId) },
                online = { container.requireClient().getAlbum(albumId) },
            )
        }
    }
    val state by vm.state.collectAsState()
    val pins by container.downloads.progress.collectAsState()
    val downloaded by container.downloads.songIds.collectAsState()
    val playing by container.playback.state.collectAsState()
    val selection = rememberSongSelection()

    LoadView(state, onRetry = vm::reload) { album ->
        fun start(index: Int) {
            val client = container.client() ?: return
            container.playback.play(QueueMapper.entries(album.song, album.artId, client), index)
        }
        fun playAll() {
            val client = container.client() ?: return
            container.playback.playAll(QueueMapper.entries(album.song, album.artId, client))
        }
        Column(Modifier.fillMaxSize()) {
        SelectionBar(selection, album.song.map { it.id }, album.song)
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
            item {
                Box(Modifier.fillMaxWidth()) {
                Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    CoverImage(album.artId, Modifier.fillMaxWidth(0.7f).aspectRatio(1f), sizePx = 800)
                    Spacer(Modifier.height(16.dp))
                    Text(album.name, style = MaterialTheme.typography.headlineSmall, color = TextPrimary, textAlign = TextAlign.Center)
                    Text(album.subtitle(), color = TextSecondary, textAlign = TextAlign.Center)
                    Spacer(Modifier.height(16.dp))
                    PlayControls(onPlay = { playAll() }) {
                        DownloadToggle(DownloadPolicy.statusOf(pins, Pin.ALBUM, album.id), onClick = {
                            container.uiScope.launch { container.downloads.toggleAlbum(album) }
                        }, circle = true)
                    }
                }
                Box(Modifier.align(Alignment.TopEnd).padding(4.dp)) {
                    // Play, Shuffle, Play next, Add to queue, Add to playlist, Favourite, Go to artist (the desktop's album menu).
                    AddAllMenuButton(
                        album.name, "Add to playlist…",
                        extra = listOfNotNull(
                            album.artistId?.let { id -> "Go to artist" to { onArtist(id) } },
                            "Select songs" to { selection.selectAll(album.song.map { it.id }) },
                        ),
                        queueSongs = { album.song }, queueCover = album.artId,
                        favourite = Triple(StarKind.Album, album.id, album.starred != null),
                        radioSeed = "album" to album.id,
                    ) { album.song.map { it.id } }
                }
                }
            }
            itemsIndexed(album.song, key = { _, s -> s.id }) { index, song ->
                Box(Modifier.groupRow(index, album.song.size)) {
                    SongRow(
                        id = song.id, title = song.title ?: "Unknown title", subtitle = null, selection = selection,
                        current = playing.mediaId == song.id, onPlay = { start(index) }, song = song,
                        leading = {
                            Text(
                                (song.track ?: (index + 1)).toString(), Modifier.width(32.dp),
                                color = if (playing.mediaId == song.id) AccentText else TextSecondary, style = MaterialTheme.typography.bodyMedium,
                            )
                        },
                        trailing = {
                            if (song.id in downloaded) DownloadedMark(Modifier.padding(end = 8.dp))
                            song.duration?.let { Text(TimeFormat.clock(it * 1000L), color = TextSecondary, style = MaterialTheme.typography.bodySmall) }
                        },
                    )
                }
            }
        }
        }
    }
}
