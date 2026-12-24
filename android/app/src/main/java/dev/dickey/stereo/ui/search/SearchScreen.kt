package dev.dickey.stereo.ui.search

import dev.dickey.stereo.ui.components.Chevron
import dev.dickey.stereo.ui.components.groupRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import dev.dickey.stereo.ui.playlists.AddToPlaylistDialog
import dev.dickey.stereo.data.SongIds
import dev.dickey.stereo.ui.components.SelectionBar
import dev.dickey.stereo.ui.components.SongRow
import dev.dickey.stereo.ui.components.rememberSongSelection
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import dev.dickey.stereo.ui.theme.StereoIcons
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.api.Song
import dev.dickey.stereo.data.QueueMapper
import dev.dickey.stereo.data.SearchUi
import dev.dickey.stereo.data.searchFlow
import dev.dickey.stereo.ui.artists.ArtistRow
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.SongThumb
import dev.dickey.stereo.ui.components.SectionTitle
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.radio.ReqSearchUi
import dev.dickey.stereo.radio.ReqSearchResponse
import dev.dickey.stereo.radio.Requests
import dev.dickey.stereo.ui.requests.notInLibrary
import dev.dickey.stereo.ui.requests.requestAlbumFromSearch
import dev.dickey.stereo.ui.requests.visible
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.flow.MutableStateFlow

@Composable
fun SearchScreen(onArtist: (String) -> Unit, onAlbum: (String) -> Unit, focusRequest: Int = 0, onRequestArtist: (String) -> Unit = {}, onRequests: () -> Unit = {}) {
    val container = LocalContainer.current
    var text by rememberSaveable { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    // Each tap on the Search tab bumps [focusRequest]; coming Back from an artist or album doesn't, so the keyboard
    // only opens when you asked for search.
    var handledFocus by rememberSaveable { mutableIntStateOf(0) }
    LaunchedEffect(focusRequest) {
        if (focusRequest != handledFocus) {
            handledFocus = focusRequest
            focus.requestFocus()
            keyboard?.show()
        }
    }
    val queries = remember { MutableStateFlow(text) }
    val results = remember { searchFlow(queries) { q -> container.requireClient().search3(q) } }
    val ui by results.collectAsState(SearchUi.Idle)
    // "Not in your library": MusicBrainz via Lidarr, through the radio server. Hidden when Lidarr isn't set up.
    val reqResults = remember { Requests.searchFlow(queries) { q ->
        // No radio server: nothing to request from, so the section stays hidden.
        if (container.radioPrefs.stationUrl().isBlank()) ReqSearchResponse() else container.radioApi.requestSearch(q)
    } }
    val reqUi by reqResults.collectAsState(ReqSearchUi.Hidden)
    val sessionRequested by container.requestedMbids.collectAsState()
    var reqBusy by remember { mutableStateOf(setOf<String>()) }
    val context = androidx.compose.ui.platform.LocalContext.current
    LaunchedEffect(text) { queries.value = text }
    val selection = rememberSongSelection()
    val playing by container.playback.state.collectAsState()

    Column(Modifier.fillMaxSize()) {
        SelectionBar(selection, (ui as? SearchUi.Results)?.result?.song?.map { it.id }.orEmpty(), (ui as? SearchUi.Results)?.result?.song.orEmpty())
        Text("Search", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(16.dp))
        OutlinedTextField(
            value = text, onValueChange = { text = it }, singleLine = true, placeholder = { Text("Search artists, albums, songs") },
            leadingIcon = { Icon(StereoIcons.Search, contentDescription = null, tint = TextSecondary) },
            trailingIcon = {
                if (text.isNotEmpty()) IconButton(onClick = { text = ""; focus.requestFocus(); keyboard?.show() }) {
                    Icon(StereoIcons.Close, contentDescription = "Clear search", tint = TextSecondary)
                }
            },
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp).focusRequester(focus),
        )
        Box(Modifier.fillMaxSize()) {
            when (val s = ui) {
                SearchUi.Idle -> {}
                SearchUi.Searching -> CircularProgressIndicator(Modifier.align(Alignment.TopCenter).padding(24.dp).size(28.dp), color = AccentText, strokeWidth = 2.dp)
                is SearchUi.Failed -> Text(s.message, color = TextSecondary, modifier = Modifier.padding(16.dp))
                is SearchUi.Results -> {
                    val r = s.result
                    if (r.artist.isEmpty() && r.album.isEmpty() && r.song.isEmpty() && !reqUi.visible()) {
                        Text("No results", color = TextSecondary, modifier = Modifier.padding(16.dp))
                    } else LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
                        if (r.artist.isNotEmpty()) {
                            item { SectionTitle("Artists") }
                            itemsIndexed(r.artist, key = { _, it -> "ar-${it.id}" }) { i, it -> Box(Modifier.groupRow(i, r.artist.size)) { ArtistRow(it, onArtist) } }
                        }
                        if (r.album.isNotEmpty()) {
                            item { SectionTitle("Albums") }
                            itemsIndexed(r.album, key = { _, it -> "al-${it.id}" }) { i, album ->
                                var adding by remember { mutableStateOf(false) }
                                if (adding) AddToPlaylistDialog(album.name, onDismiss = { adding = false }) { SongIds.album(container.requireClient(), album.id) }
                                Row(
                                    Modifier.groupRow(i, r.album.size).fillMaxWidth().combinedClickable(onLongClick = { adding = true }) { onAlbum(album.id) }.padding(horizontal = 16.dp, vertical = 6.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    CoverImage(album.artId, Modifier.size(48.dp), sizePx = 150)
                                    Column(Modifier.weight(1f).padding(start = 12.dp)) {
                                        Text(album.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                        Text(album.artist.orEmpty(), color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 1)
                                    }
                                    Chevron(Modifier.padding(start = 8.dp))
                                }
                            }
                        }
                        if (r.song.isNotEmpty()) {
                            item { SectionTitle("Songs") }
                            items(r.song.size, key = { "so-${r.song[it].id}" }) { i ->
                                Box(Modifier.groupRow(i, r.song.size)) {
                                    val song = r.song[i]
                                    SongRow(
                                        id = song.id, title = song.title ?: "Unknown title",
                                        subtitle = listOfNotNull(song.artist, song.album).joinToString(" · "),
                                        selection = selection, current = playing.mediaId == song.id,
                                        onPlay = { play(container, r.song, i) }, song = song,
                                        leading = { SongThumb(song.coverArt) },
                                    )
                                }
                            }
                        }
                        notInLibrary(
                            reqUi, sessionRequested, onRequestArtist,
                            onAddAlbum = { a -> requestAlbumFromSearch(container, context, a) { b -> reqBusy = if (b) reqBusy + a.mbid else reqBusy - a.mbid } },
                            requesting = reqBusy, onRequests = onRequests,
                        )
                    }
                }
            }
        }
    }
}

private fun play(container: dev.dickey.stereo.AppContainer, songs: List<Song>, index: Int) {
    val client = container.client() ?: return
    container.playback.play(QueueMapper.entries(songs, null, client), source = dev.dickey.stereo.playback.PlaySource.Search, startIndex = index)
}
