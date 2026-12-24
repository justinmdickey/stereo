package dev.dickey.stereo.ui.playlists

import dev.dickey.stereo.ui.components.GroupMargin
import dev.dickey.stereo.ui.components.groupRow
import dev.dickey.stereo.ui.theme.StereoIcons
import android.widget.Toast
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import dev.dickey.stereo.ui.components.QuietButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.R
import dev.dickey.stereo.api.Playlist
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.LoadViewModel
import dev.dickey.stereo.data.QueueMapper
import dev.dickey.stereo.data.without
import dev.dickey.stereo.data.TimeFormat
import dev.dickey.stereo.download.DownloadPolicy
import dev.dickey.stereo.download.Pin
import dev.dickey.stereo.download.withOfflineFallback
import dev.dickey.stereo.ui.components.PlayControls
import dev.dickey.stereo.ui.components.QueueMenuItems
import dev.dickey.stereo.ui.components.rememberQueueActions
import dev.dickey.stereo.ui.components.DownloadToggle
import dev.dickey.stereo.ui.components.DownloadedMark
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.SongThumb
import dev.dickey.stereo.ui.components.LoadView
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Hairline
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** "41 songs · 2 h 38 m" */
fun Playlist.meta(): String {
    val songs = songCount ?: entry.size
    val parts = mutableListOf("$songs song" + if (songs == 1) "" else "s")
    duration?.takeIf { it > 0 }?.let { secs ->
        val h = secs / 3600; val m = (secs % 3600) / 60
        parts += if (h > 0) "$h h $m m" else "$m m"
    }
    return parts.joinToString(" · ")
}

/** The Playlists tab's list; [offline] when the server could not be reached and only downloaded playlists are shown. */
data class PlaylistList(val items: List<Playlist>, val offline: Boolean)

/** Runs a server change, reports failures as a toast, and returns whether it worked. */
private suspend fun attempt(context: android.content.Context, block: suspend () -> Unit): Boolean = try {
    block(); true
} catch (e: CancellationException) {
    throw e
} catch (e: Exception) {
    Toast.makeText(context, AuthRepository.describe(e), Toast.LENGTH_LONG).show(); false
}

/**
 * Deletes a playlist. It leaves every list at once (hidden); the server call runs on the app scope so leaving the screen
 * does not cancel it. If the server refuses, the playlist comes back with an error toast; if it works, a download pin goes too.
 */
fun deletePlaylistNow(container: dev.dickey.stereo.AppContainer, context: android.content.Context, id: String) {
    container.hiddenPlaylists.hide(id)
    container.uiScope.launch {
        if (attempt(context) { container.requireClient().deletePlaylist(id) }) {
            container.downloads.forgetPlaylist(id)
        } else {
            container.hiddenPlaylists.unhide(id)
        }
    }
}

@Composable
private fun DeletePlaylistDialog(name: String, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Raised,
        title = { Text("Delete “$name”?") },
        text = { Text("This removes it from Navidrome for every app. The songs stay in your library.", color = TextSecondary) },
        confirmButton = { QuietButton(onClick = onConfirm) { Text("Delete", color = AccentText) } },
        dismissButton = { QuietButton(onClick = onDismiss) { Text("Cancel", color = TextSecondary) } },
    )
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun PlaylistsScreen(onPlaylist: (String) -> Unit, onAiPlaylist: () -> Unit = {}) {
    val container = LocalContainer.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val vm = viewModel<LoadViewModel<PlaylistList>>(key = "playlists:${container.accountKey()}") {
        LoadViewModel {
            withOfflineFallback(
                offline = { container.downloads.offline.playlists().takeIf { it.isNotEmpty() }?.let { PlaylistList(it, true) } },
                online = { PlaylistList(container.requireClient().getPlaylists(), false) },
            )
        }
    }
    val state by vm.state.collectAsState()
    val pins by container.downloads.progress.collectAsState()
    var creating by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    val hidden by container.hiddenPlaylists.ids.collectAsState()
    var rowMenuFor by remember { mutableStateOf<String?>(null) }
    // AI playlists are built by the optional radio server.
    val radioConfigured by container.radioPrefs.configured.collectAsState(initial = false)
    var deletingPlaylist by remember { mutableStateOf<Playlist?>(null) }
    // Coming back from a playlist that was edited: show the server's current list (the old one stays up meanwhile).
    LaunchedEffect(Unit) { if (state !is dev.dickey.stereo.data.Load.Loading) vm.refresh() }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Playlists", style = MaterialTheme.typography.headlineMedium, modifier = Modifier.weight(1f))
            StereoIconButton(StereoIcons.Plus, "New playlist", { creating = true })
            if (radioConfigured) Box {
                StereoIconButton(StereoIcons.More, "Playlists menu", { menu = true })
                DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = Raised) {
                    DropdownMenuItem(text = { Text("AI playlist") }, onClick = { menu = false; onAiPlaylist() })
                }
            }
        }
        if (radioConfigured) OutlinedButton(
            onClick = onAiPlaylist,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        ) {
            Icon(StereoIcons.Sparkle, contentDescription = null, tint = AccentText, modifier = Modifier.size(18.dp))
            Text("New AI playlist", color = AccentText, modifier = Modifier.padding(start = 8.dp))
        }
        LoadView(state, onRetry = vm::reload) { loaded ->
            val data = loaded.copy(items = loaded.items.without(hidden))
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
                item { StorageCard(Modifier.padding(horizontal = GroupMargin, vertical = 8.dp)) }
                if (data.offline) item {
                    Text("Server not reachable. Showing downloaded playlists.", color = TextMuted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
                }
                if (data.items.isEmpty()) item {
                    Text(
                        "No playlists yet. Tap + to make one, or long-press any song to add it to a new one.",
                        color = TextSecondary, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(24.dp),
                    )
                }
                itemsIndexed(data.items, key = { _, p -> p.id }) { i, p ->
                    Box(Modifier.groupRow(i, data.items.size)) {
                        Row(
                            Modifier.fillMaxWidth().combinedClickable(onLongClick = { rowMenuFor = p.id }, onClick = { onPlaylist(p.id) })
                                .padding(start = 12.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            CoverImage(p.coverArt, Modifier.size(56.dp), sizePx = 200)
                            Column(Modifier.weight(1f).padding(start = 14.dp)) {
                                Text(p.name, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyLarge)
                                Text(p.meta(), color = TextMuted, style = MaterialTheme.typography.bodySmall)
                            }
                            DownloadToggle(DownloadPolicy.statusOf(pins, Pin.PLAYLIST, p.id), onClick = {
                                container.uiScope.launch { container.downloads.togglePlaylist(p) }
                            })
                            // Long-press opens this menu; the "…" button is for people who do not know to long-press.
                            Box {
                                StereoIconButton(StereoIcons.More, "Playlist options", { rowMenuFor = p.id }, tint = TextSecondary)
                                DropdownMenu(rowMenuFor == p.id, onDismissRequest = { rowMenuFor = null }, containerColor = Raised) {
                                    DropdownMenuItem(text = { Text("Delete playlist") }, onClick = { rowMenuFor = null; deletingPlaylist = p })
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    deletingPlaylist?.let { p ->
        DeletePlaylistDialog(p.name, onDismiss = { deletingPlaylist = null }) {
            deletingPlaylist = null
            deletePlaylistNow(container, context, p.id)
        }
    }
    if (creating) {
        NameDialog("New playlist", "", "Create", onDismiss = { creating = false }) { name ->
            creating = false
            scope.launch {
                var newId: String? = null
                if (attempt(context) { newId = container.requireClient().createPlaylist(name)?.id }) {
                    vm.reload()
                    newId?.let(onPlaylist)
                }
            }
        }
    }
}

@Composable
fun PlaylistScreen(playlistId: String, onDeleted: () -> Unit) {
    val container = LocalContainer.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val vm = viewModel<LoadViewModel<Playlist>>(key = "playlist:$playlistId:${container.accountKey()}") {
        LoadViewModel {
            withOfflineFallback(
                offline = { container.downloads.offline.playlist(playlistId) },
                online = { container.requireClient().getPlaylist(playlistId) },
            )
        }
    }
    val state by vm.state.collectAsState()
    val pins by container.downloads.progress.collectAsState()
    val downloaded by container.downloads.songIds.collectAsState()
    val playing by container.playback.state.collectAsState()
    val queue = rememberQueueActions()
    var menu by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }

    LoadView(state, onRetry = vm::reload) { pl ->
        fun start(index: Int) {
            val client = container.client() ?: return
            if (pl.entry.isEmpty()) return
            container.playback.play(QueueMapper.entries(pl.entry, pl.coverArt, client), index, source = dev.dickey.stereo.playback.PlaySource.Playlist(pl.name))
        }
        fun playAll() {
            val client = container.client() ?: return
            container.playback.playAll(QueueMapper.entries(pl.entry, pl.coverArt, client), dev.dickey.stereo.playback.PlaySource.Playlist(pl.name))
        }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
            item {
                Box(Modifier.fillMaxWidth()) {
                    Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        CoverImage(pl.coverArt, Modifier.fillMaxWidth(0.6f).aspectRatio(1f), sizePx = 800)
                        Spacer(Modifier.height(16.dp))
                        Text(pl.name, style = MaterialTheme.typography.headlineSmall, color = TextPrimary, textAlign = TextAlign.Center)
                        Text(pl.meta(), color = TextSecondary, textAlign = TextAlign.Center)
                        Spacer(Modifier.height(16.dp))
                        PlayControls(onPlay = { playAll() }) {
                            DownloadToggle(DownloadPolicy.statusOf(pins, Pin.PLAYLIST, pl.id), onClick = {
                                container.uiScope.launch { container.downloads.togglePlaylist(pl) }
                            }, circle = true)
                        }
                    }
                    Box(Modifier.align(Alignment.TopEnd).padding(4.dp)) {
                        StereoIconButton(StereoIcons.More, "Playlist options", { menu = true })
                        DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = Raised) {
                            DropdownMenuItem(text = { Text("Start radio") }, onClick = { menu = false; queue.startRadio("playlist", pl.id) })
                            QueueMenuItems(onDone = { menu = false }) { next -> queue.songs(pl.entry, next, pl.coverArt) }
                            DropdownMenuItem(text = { Text("Rename") }, onClick = { menu = false; renaming = true })
                            DropdownMenuItem(text = { Text("Delete playlist") }, onClick = { menu = false; deleting = true })
                        }
                    }
                }
            }
            if (pl.entry.isEmpty()) item {
                Text(
                    "Empty. Long-press a song anywhere, or use the + on Now Playing, to add it here.",
                    color = TextSecondary, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(24.dp),
                )
            }
            // A playlist can hold the same song twice, so rows are keyed by position, not song id.
            itemsIndexed(pl.entry) { index, song ->
                val current = playing.mediaId == song.id
                var rowMenu by remember { mutableStateOf(false) }
                Row(
                    Modifier.groupRow(index, pl.entry.size).fillMaxWidth().clickable { start(index) }.padding(start = 12.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    SongThumb(song.coverArt)
                    Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                        Text(song.title ?: "Unknown title", maxLines = 1, overflow = TextOverflow.Ellipsis, color = if (current) AccentText else TextPrimary)
                        Text(
                            listOfNotNull(song.artist, song.duration?.let { TimeFormat.clock(it * 1000L) }).joinToString(" · "),
                            maxLines = 1, overflow = TextOverflow.Ellipsis, color = TextSecondary, style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    if (song.id in downloaded) DownloadedMark()
                    Box {
                        StereoIconButton(StereoIcons.More, "Song options", { rowMenu = true }, tint = TextSecondary)
                        DropdownMenu(rowMenu, onDismissRequest = { rowMenu = false }, containerColor = Raised) {
                            QueueMenuItems(onDone = { rowMenu = false }) { next -> queue.songs(listOf(song), next, pl.coverArt) }
                            DropdownMenuItem(text = { Text("Remove from playlist") }, onClick = {
                                rowMenu = false
                                scope.launch {
                                    if (attempt(context) { container.requireClient().updatePlaylist(pl.id, removeIndexes = listOf(index)) }) vm.reload()
                                }
                            })
                        }
                    }
                }
            }
        }
        if (renaming) {
            NameDialog("Rename playlist", pl.name, "Save", onDismiss = { renaming = false }) { name ->
                renaming = false
                scope.launch { if (attempt(context) { container.requireClient().updatePlaylist(pl.id, name = name) }) vm.reload() }
            }
        }
        if (deleting) {
            DeletePlaylistDialog(pl.name, onDismiss = { deleting = false }) {
                deleting = false
                // Leave first: the playlist is already gone from every list, and a refused delete brings it back with a toast.
                deletePlaylistNow(container, context, pl.id)
                onDeleted()
            }
        }
    }
}

@Composable
fun NameDialog(title: String, initial: String, confirm: String, onDismiss: () -> Unit, onConfirm: (String) -> Unit) {
    var name by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Raised,
        title = { Text(title) },
        text = { OutlinedTextField(name, { name = it }, singleLine = true, label = { Text("Name") }) },
        confirmButton = { QuietButton(onClick = { onConfirm(name.trim()) }, enabled = name.isNotBlank()) { Text(confirm, color = AccentText) } },
        dismissButton = { QuietButton(onClick = onDismiss) { Text("Cancel", color = TextSecondary) } },
    )
}

/** Pick a playlist (or make a new one) and add [songIds] to it. Shown from a song long-press and from Now Playing. */
@Composable
fun AddToPlaylistDialog(songIds: List<String>, label: String, onDismiss: () -> Unit) =
    AddToPlaylistDialog(label, onDismiss) { songIds }

/** Same, for an album or artist whose song ids are fetched only once a playlist is picked. */
@Composable
fun AddToPlaylistDialog(label: String, onDismiss: () -> Unit, songIds: suspend () -> List<String>) {
    val container = LocalContainer.current
    val context = LocalContext.current
    // Not rememberCoroutineScope: the dialog closes straight away and would cancel the write.
    val scope = container.uiScope
    var lists by remember { mutableStateOf<List<Playlist>?>(null) }
    var creating by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        attempt(context) { lists = container.requireClient().getPlaylists() }.also { if (!it) onDismiss() }
    }
    fun added(name: String, n: Int) =
        Toast.makeText(context, if (n == 1) "Added to $name" else "Added $n songs to $name", Toast.LENGTH_SHORT).show()

    if (creating) {
        NameDialog("New playlist", "", "Create", onDismiss = onDismiss) { name ->
            scope.launch {
                var ids = emptyList<String>()
                if (attempt(context) { ids = songIds(); container.requireClient().createPlaylist(name, ids) }) added(name, ids.size)
            }
            onDismiss()
        }
        return
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Raised,
        title = { Text("Add “$label” to…", maxLines = 2, overflow = TextOverflow.Ellipsis) },
        text = {
            val hiddenNow by container.hiddenPlaylists.ids.collectAsState()
            val l = lists?.without(hiddenNow)
            if (l == null) {
                Box(Modifier.fillMaxWidth().height(120.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = AccentText) }
            } else {
                LazyColumn(Modifier.heightIn(max = 360.dp)) {
                    item {
                        Row(Modifier.fillMaxWidth().clickable { creating = true }.padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                            Icon(StereoIcons.Plus, contentDescription = null, tint = AccentText)
                            Text("New playlist", color = AccentText, modifier = Modifier.padding(start = 12.dp))
                        }
                        HorizontalDivider(color = Hairline)
                    }
                    items(l, key = { it.id }) { p ->
                        Column(
                            Modifier.fillMaxWidth().clickable {
                                scope.launch {
                                    var ids = emptyList<String>()
                                    if (attempt(context) { ids = songIds(); container.requireClient().updatePlaylist(p.id, addSongIds = ids) }) added(p.name, ids.size)
                                }
                                onDismiss()
                            }.padding(vertical = 10.dp),
                        ) {
                            Text(p.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(p.meta(), color = TextMuted, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
        },
        confirmButton = {},
        dismissButton = { QuietButton(onClick = onDismiss) { Text("Cancel", color = TextSecondary) } },
    )
}
