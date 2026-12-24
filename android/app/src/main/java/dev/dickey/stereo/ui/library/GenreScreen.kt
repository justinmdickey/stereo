package dev.dickey.stereo.ui.library

import dev.dickey.stereo.ui.components.groupRow
import dev.dickey.stereo.ui.theme.Track
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Song
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.GenreInsights
import dev.dickey.stereo.data.LoadViewModel
import dev.dickey.stereo.data.MixRecipes
import dev.dickey.stereo.data.QueueMapper
import dev.dickey.stereo.data.Swatches
import dev.dickey.stereo.playback.PlaySource
import dev.dickey.stereo.ui.components.AlbumTile
import dev.dickey.stereo.ui.components.InitialAvatar
import dev.dickey.stereo.ui.components.LoadView
import dev.dickey.stereo.ui.components.SectionTitle
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.SongThumb
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.mixes.bgColor
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

data class GenreData(
    val albums: List<Album>,
    val artists: List<GenreInsights.TopArtist>,
    val topSongs: List<Song>,
    val songCount: Int?,
    val albumCount: Int?,
    /** The name shown: the canonical genre's label when the server's cleaned genres have it, else the tag the page was opened with. */
    val title: String,
    /** Album ids Shuffle draws from for a cleaned genre (it and its subgenres); empty for a raw-tag genre. */
    val shuffleAlbumIds: List<String> = emptyList(),
    /** The genre name the mix is built from (a raw tag, which is what Subsonic understands). */
    val mixGenre: String,
)

@Composable
fun GenreScreen(genre: String, onBack: () -> Unit, onAlbum: (String) -> Unit, onArtist: (String) -> Unit, onMix: (String) -> Unit) {
    val container = LocalContainer.current
    val cleanVersion by container.genres.store.collectAsState()
    val vm = viewModel<LoadViewModel<GenreData>>(key = "genre:$genre:${container.accountKey()}:${cleanVersion?.version}") {
        LoadViewModel {
            val api = container.requireClient()
            container.genres.load()
            val clean = container.genres.store.value?.takeIf { it.ready }
            val key = clean?.resolve(genre)
            if (clean != null && key != null) {
                // The server's cleaned genre: its albums plus its subgenres' (an album can be in several genres).
                coroutineScope {
                    val ids = clean.albumIds(key, sub = true).toHashSet()
                    val tags = clean.rawTags(key, sub = true).take(6)
                    val songs = tags.map { t -> async { runCatching { api.getSongsByGenre(t, 100) }.getOrDefault(emptyList()) } }
                    val a = container.allAlbums().filter { it.id in ids }
                    val label = clean.canon[key]?.label ?: genre
                    val mixTag = clean.rawTags(key, sub = false).let { own -> own.firstOrNull { it.equals(label, true) } ?: own.firstOrNull() } ?: tags.firstOrNull() ?: genre
                    GenreData(
                        a, GenreInsights.topArtists(a), GenreInsights.mostPlayed(songs.flatMap { it.await() }.distinctBy { it.id }),
                        a.sumOf { it.songCount ?: 0 }.takeIf { it > 0 }, a.size, label, a.map { it.id }, mixTag,
                    )
                }
            } else coroutineScope {
                val albums = async { api.getAlbumList2("byGenre", 40, genre = genre).album }
                // The extras are optional: the page still works without them.
                val songs = async { runCatching { api.getSongsByGenre(genre, 200) }.getOrDefault(emptyList()) }
                val counts = async { runCatching { api.getGenres().firstOrNull { it.value.equals(genre, true) } }.getOrNull() }
                val a = albums.await()
                GenreData(a, GenreInsights.topArtists(a), GenreInsights.mostPlayed(songs.await()), counts.await()?.songCount, counts.await()?.albumCount, genre, emptyList(), genre)
            }
        }
    }
    val state by vm.state.collectAsState()
    val playing by container.playback.state.collectAsState()
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val swatch = Swatches.forKey(genre)

    Box(Modifier.fillMaxSize()) {
        LoadView(state, onRetry = vm::reload) { data ->
            fun playSongs(songs: List<Song>, index: Int, shuffle: Boolean = container.playback.shuffleOn.value) {
                val client = container.client() ?: return
                if (songs.isEmpty()) return
                container.playback.play(QueueMapper.entries(songs, null, client), index, shuffle, PlaySource.Mix(genre))
            }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
                item {
                    Column(
                        Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(swatch.bgColor(), Background))).padding(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        StereoIconButton(StereoIcons.Back, "Back", onBack, Modifier.padding(start = 0.dp))
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text("GENRE", fontSize = 11.sp, fontWeight = FontWeight.Bold, letterSpacing = 1.2.sp, color = AccentText)
                            Text(data.title, fontSize = 32.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
                            Text(subtitle(data), fontSize = 13.sp, color = TextSecondary)
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Button(
                                onClick = {
                                    val client = container.client() ?: return@Button
                                    scope.launch {
                                        try {
                                            val songs = if (data.shuffleAlbumIds.isNotEmpty()) {
                                                // a cleaned genre: songs of a random dozen of its albums (artist-borrowed ones too)
                                                data.shuffleAlbumIds.shuffled().take(12).flatMap { runCatching { client.getAlbum(it).song }.getOrDefault(emptyList()) }
                                            } else client.getRandomSongs(100, genre = genre)
                                            if (songs.isEmpty()) snackbar.showSnackbar("No songs found for ${data.title}")
                                            else playSongs(songs, 0, true)
                                        } catch (e: CancellationException) {
                                            throw e
                                        } catch (e: Exception) {
                                            snackbar.showSnackbar(AuthRepository.describe(e))
                                        }
                                    }
                                },
                                modifier = Modifier.height(44.dp),
                                colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = OnAccent),
                            ) {
                                Icon(StereoIcons.Shuffle, contentDescription = null, Modifier.size(18.dp))
                                Spacer(Modifier.width(8.dp)); Text("Shuffle all")
                            }
                            OutlinedButton(onClick = { onMix("genre:${data.mixGenre}") }, modifier = Modifier.height(44.dp), border = BorderStroke(1.dp, Track)) {
                                Icon(StereoIcons.Sparkle, contentDescription = null, Modifier.size(18.dp), tint = AccentText)
                                Spacer(Modifier.width(8.dp)); Text("${data.title} mix", color = TextPrimary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
                if (data.artists.isNotEmpty()) {
                    item { SectionTitle("Top artists", Modifier.padding(top = 12.dp)) }
                    item {
                        LazyRow(contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                            items(data.artists, key = { it.id }) { a ->
                                Column(
                                    Modifier.width(72.dp).heightIn(min = 44.dp).clickable(onClickLabel = "Open ${a.name}") { onArtist(a.id) },
                                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    InitialAvatar(a.name, a.coverArt, size = 72.dp, sizePx = 220)
                                    Text(a.name, fontSize = 14.sp, textAlign = TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.fillMaxWidth())
                                }
                            }
                        }
                    }
                }
                if (data.albums.isNotEmpty()) {
                    item { SectionTitle("Albums", Modifier.padding(top = 12.dp)) }
                    item {
                        LazyRow(contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            items(data.albums, key = { it.id }) { AlbumTile(it, onClick = { onAlbum(it.id) }, modifier = Modifier.width(120.dp)) }
                        }
                    }
                }
                if (data.topSongs.isNotEmpty()) {
                    item { SectionTitle("Most played here", Modifier.padding(top = 12.dp)) }
                    itemsIndexed(data.topSongs, key = { _, s -> s.id }) { i, song ->
                        val current = playing.mediaId == song.id
                        Row(
                            Modifier.groupRow(i, data.topSongs.size).fillMaxWidth().heightIn(min = 52.dp).clickable { playSongs(data.topSongs, i) }.padding(horizontal = 12.dp, vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Text("${i + 1}", Modifier.width(20.dp), fontSize = 13.sp, color = TextMuted)
                            SongThumb(song.coverArt)
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(song.title ?: "Unknown title", maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 15.sp, fontWeight = FontWeight.Medium, color = if (current) AccentText else TextPrimary)
                                Text("${song.artist ?: "Unknown artist"} · ${MixRecipes.plays(song.playCount ?: 0)}", maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp, color = TextMuted)
                            }
                        }
                    }
                }
                if (data.albums.isEmpty()) item { Text("Nothing tagged ${data.title} in this library.", color = TextSecondary, modifier = Modifier.padding(20.dp)) }
            }
        }
        SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).padding(16.dp))
    }
}

private fun subtitle(d: GenreData): String {
    val parts = mutableListOf<String>()
    (d.songCount)?.let { parts += "$it songs" }
    (d.albumCount ?: d.albums.size.takeIf { it > 0 })?.let { parts += "$it albums" }
    if (d.artists.isNotEmpty()) parts += "${d.artists.size}${if (d.artists.size >= 10) "+" else ""} artists"
    return parts.joinToString(" · ")
}
