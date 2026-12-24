package dev.dickey.stereo.ui.mixes

import dev.dickey.stereo.ui.components.groupRow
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.BorderStroke
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.LoadViewModel
import dev.dickey.stereo.data.Mix
import dev.dickey.stereo.data.MixRecipes
import dev.dickey.stereo.data.QueueMapper
import dev.dickey.stereo.playback.PlaySource
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.SongThumb
import dev.dickey.stereo.ui.components.LoadView
import dev.dickey.stereo.ui.components.PlayControls
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.playlists.AddToPlaylistDialog
import dev.dickey.stereo.ui.components.QueueMenuItems
import dev.dickey.stereo.ui.components.rememberQueueActions
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale

/** The "why this song" colour: the accent as text. */
private val WhyColor: androidx.compose.ui.graphics.Color @Composable get() = dev.dickey.stereo.ui.theme.AccentText

@Composable
fun MixScreen(mixId: String, onBack: () -> Unit) {
    val container = LocalContainer.current
    val vm = viewModel<LoadViewModel<Mix>>(key = "mix:$mixId:${container.accountKey()}") {
        LoadViewModel { container.mixes.mix(mixId) }
    }
    val state by vm.state.collectAsState()
    val playing by container.playback.state.collectAsState()
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()

    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            StereoIconButton(StereoIcons.Back, "Back", onBack, Modifier.padding(start = 8.dp, top = 4.dp))
            LoadView(state, onRetry = vm::reload) { mix ->
                fun start(index: Int) {
                    val client = container.client() ?: return
                    if (mix.songs.isEmpty()) return
                    container.playback.play(QueueMapper.entries(mix.songs.map { it.song }, null, client), index, source = PlaySource.Mix(mix.info.name))
                }
                fun playAll() {
                    val client = container.client() ?: return
                    container.playback.playAll(QueueMapper.entries(mix.songs.map { it.song }, null, client), PlaySource.Mix(mix.info.name))
                }
                fun saveAsPlaylist(mix: Mix) {
                    val client = container.client() ?: return
                    if (mix.songs.isEmpty()) return
                    val name = "${mix.info.name} · ${LocalDate.now().format(DateTimeFormatter.ofPattern("MMM d", Locale.getDefault()))}"
                    scope.launch {
                        snackbar.showSnackbar(
                            try {
                                client.createPlaylist(name, mix.songs.map { it.song.id })
                                "Saved as playlist “$name”"
                            } catch (e: CancellationException) {
                                throw e
                            } catch (e: Exception) {
                                AuthRepository.describe(e)
                            },
                        )
                    }
                }
                LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
                    item {
                        Box(Modifier.fillMaxWidth()) {
                            Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                                MixCover(mix.info, 200.dp)
                                Spacer(Modifier.height(16.dp))
                                Text(mix.info.name, style = MaterialTheme.typography.headlineSmall, color = TextPrimary, textAlign = TextAlign.Center)
                                Text(mix.info.description, color = TextSecondary, textAlign = TextAlign.Center)
                                Text(meta(mix), color = TextMuted, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
                                Spacer(Modifier.height(16.dp))
                                PlayControls(onPlay = { playAll() }) {
                                    StereoIconButton(StereoIcons.Playlists, "Save as playlist", { saveAsPlaylist(mix) }, tint = TextSecondary, circle = true)
                                }
                            }
                            Box(Modifier.align(Alignment.TopEnd).padding(4.dp)) {
                                var menu by remember { mutableStateOf(false) }
                                StereoIconButton(StereoIcons.More, "Mix options", { menu = true })
                                DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = Raised) {
                                    DropdownMenuItem(text = { Text("Save as playlist") }, onClick = { menu = false; saveAsPlaylist(mix) })
                                    DropdownMenuItem(text = { Text("New mix") }, onClick = { menu = false; container.mixes.regenerate(mixId); vm.reload() })
                                }
                            }
                        }
                    }
                    if (mix.songs.isEmpty()) item {
                        Text("Nothing to put in this mix yet. Play more music, then try New mix.", color = TextSecondary, modifier = Modifier.padding(20.dp))
                    }
                    itemsIndexed(mix.songs, key = { _, s -> s.song.id }) { index, ms ->
                        val song = ms.song
                        val current = playing.mediaId == song.id
                        var menu by remember { mutableStateOf(false) }
                        var adding by remember { mutableStateOf(false) }
                        val queue = rememberQueueActions()
                        if (adding) AddToPlaylistDialog(listOf(song.id), song.title ?: "song", onDismiss = { adding = false })
                        Row(
                            Modifier.groupRow(index, mix.songs.size).fillMaxWidth().clickable { start(index) }.padding(start = 12.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            SongThumb(song.coverArt)
                            Column(Modifier.weight(1f).padding(horizontal = 12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(song.title ?: "Unknown title", maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 15.sp, fontWeight = FontWeight.Medium, color = if (current) AccentText else TextPrimary)
                                Text(
                                    buildAnnotatedString {
                                        append(song.artist ?: "Unknown artist")
                                        append(" · ")
                                        withStyle(SpanStyle(color = WhyColor)) { append(ms.why) }
                                    },
                                    maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp, color = TextMuted,
                                )
                            }
                            Box {
                                StereoIconButton(StereoIcons.More, "More for ${song.title ?: "song"}", { menu = true }, tint = TextSecondary)
                                DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = Raised) {
                                    QueueMenuItems(onDone = { menu = false }) { next -> queue.songs(listOf(song), next) }
                                    DropdownMenuItem(text = { Text("Add to playlist…") }, onClick = { menu = false; adding = true })
                                }
                            }
                        }
                    }
                }
            }
        }
        SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).padding(16.dp))
    }
}

private fun meta(mix: Mix): String {
    val n = mix.songs.size
    val parts = mutableListOf("$n song" + if (n == 1) "" else "s")
    if (n > 0) parts += MixRecipes.duration(mix.durationSec)
    parts += "today"
    return parts.joinToString(" · ")
}
