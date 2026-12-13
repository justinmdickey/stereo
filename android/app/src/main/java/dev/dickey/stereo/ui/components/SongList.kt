package dev.dickey.stereo.ui.components

import kotlinx.coroutines.async
import dev.dickey.stereo.ui.theme.StereoIcons
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import kotlinx.coroutines.awaitAll
import dev.dickey.stereo.data.shouldStar
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.dickey.stereo.R
import dev.dickey.stereo.api.Song
import dev.dickey.stereo.playback.PlaySource
import dev.dickey.stereo.ui.playlists.AddToPlaylistDialog
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary

/** Multi-select over song ids, in the order they were picked. Long-press a song to start; Back or ✕ ends it. */
class SongSelection {
    val ids = mutableStateListOf<String>()
    val active: Boolean get() = ids.isNotEmpty()
    fun toggle(id: String) { if (!ids.remove(id)) ids.add(id) }
    fun clear() = ids.clear()
    /** Selects every id in [all] (keeping the order they are listed in). */
    fun selectAll(all: List<String>) { ids.clear(); ids.addAll(all) }
}

/** The check mark in a selected row's leading slot: smaller than any leading content, so it never grows the row. */
internal val SELECT_CHECK_SIZE: Dp = 20.dp

/** The "⋮" button's footprint, kept while the button is hidden during a selection. */
internal val SongRowMenuSlot: Dp = 48.dp

@Composable
fun rememberSongSelection() = remember { SongSelection() }

/**
 * The bar that replaces the screen's top while selecting, shared by songs, albums and artists: ✕, the count, Play, Add to queue
 * (Play next / Add to queue), Add to playlist and a "⋮" with Shuffle, Add to favourites and Select all. The desktop's bar has
 * the same actions and wording.
 */
@Composable
fun SelectionActionBar(
    count: Int,
    canSelectAll: Boolean,
    onSelectAll: () -> Unit,
    onClose: () -> Unit,
    onPlay: (shuffle: Boolean) -> Unit,
    onQueue: (next: Boolean) -> Unit,
    onPlaylist: () -> Unit,
    /** Text of the favourite item ("Add to favourites" / "Remove from favourites") and its action; null hides it. */
    favourite: Pair<String, () -> Unit>? = null,
) {
    var queueMenu by remember { mutableStateOf(false) }
    var more by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().background(Raised).padding(horizontal = 4.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        StereoIconButton(StereoIcons.Close, "Stop selecting", onClose)
        Text("$count selected", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        StereoIconButton(StereoIcons.Play, "Play", { onPlay(false) }, tint = AccentText)
        Box {
            StereoIconButton(StereoIcons.Queue, "Add to queue", { queueMenu = true }, tint = AccentText)
            DropdownMenu(queueMenu, onDismissRequest = { queueMenu = false }, containerColor = Raised) {
                QueueMenuItems(onDone = { queueMenu = false }) { next -> onQueue(next) }
            }
        }
        StereoIconButton(R.drawable.ic_playlist_add, "Add to playlist", onPlaylist, tint = AccentText)
        Box {
            StereoIconButton(StereoIcons.More, "More", { more = true }, tint = TextSecondary)
            DropdownMenu(more, onDismissRequest = { more = false }, containerColor = Raised) {
                DropdownMenuItem(text = { Text("Shuffle") }, onClick = { more = false; onPlay(true) })
                favourite?.let { (text, action) -> DropdownMenuItem(text = { Text(text) }, onClick = { more = false; action() }) }
                if (canSelectAll) DropdownMenuItem(text = { Text("Select all") }, onClick = { more = false; onSelectAll() })
            }
        }
    }
}

/** Replaces the screen's top while selecting songs: see [SelectionActionBar]. */
@Composable
fun SelectionBar(selection: SongSelection, allIds: List<String> = emptyList(), songs: List<Song> = emptyList()) {
    var adding by remember { mutableStateOf(false) }
    val queue = rememberQueueActions()
    val container = dev.dickey.stereo.LocalContainer.current
    BackHandler(enabled = selection.active) { selection.clear() }
    if (!selection.active) return
    if (adding) {
        val ids = selection.ids.toList()
        AddToPlaylistDialog(ids, "${ids.size} songs", onDismiss = { adding = false; selection.clear() })
    }
    // Songs in pick order; the ones the screen already has need no server call.
    suspend fun picked(): List<Song> {
        val ids = selection.ids.toList()
        val byId = songs.associateBy { it.id }
        val client = container.requireClient()
        return kotlinx.coroutines.coroutineScope { ids.map { id -> async { byId[id] ?: client.getSong(id) } }.awaitAll() }
    }
    SelectionActionBar(
        count = selection.ids.size,
        canSelectAll = selection.ids.size < allIds.size,
        onSelectAll = { selection.selectAll(allIds) },
        onClose = selection::clear,
        onPlay = { shuffle -> queue.playFetched(shuffle) { picked() }; selection.clear() },
        onQueue = { next -> queue.ids(selection.ids.toList(), songs, next); selection.clear() },
        onPlaylist = { adding = true },
        favourite = run {
            val byId = songs.associateBy { it.id }
            val states = selection.ids.map { id -> StarState.isStarred(id, byId[id]?.starred != null) }
            (if (shouldStar(states)) "Add to favourites" else "Remove from favourites") to {
                queue.favourite(StarKind.Song, selection.ids.map { id -> id to StarState.isStarred(id, byId[id]?.starred != null) })
            }
        },
    )
}

/**
 * A song in a list. Tap plays (or, while selecting, ticks it); long-press starts a selection; "⋮" has a one-song
 * "Add to playlist" and "Select".
 */
@Composable
fun SongRow(
    id: String,
    title: String,
    subtitle: String?,
    selection: SongSelection,
    current: Boolean,
    onPlay: () -> Unit,
    leading: @Composable () -> Unit,
    trailing: (@Composable () -> Unit)? = null,
    /** The song itself, when the list has it, so "Play next" / "Add to queue" need no server call. */
    song: Song? = null,
) {
    val queue = rememberQueueActions()
    val selected = id in selection.ids
    var menu by remember { mutableStateOf(false) }
    var adding by remember { mutableStateOf(false) }
    if (adding) AddToPlaylistDialog(listOf(id), title, onDismiss = { adding = false })
    Row(
        Modifier.fillMaxWidth()
            // Selection is a background tint only: a selected row is exactly as tall and laid out as an unselected one.
            .background(if (selected) Accent.copy(alpha = 0.14f) else androidx.compose.ui.graphics.Color.Transparent)
            .combinedClickable(
                onLongClick = { selection.toggle(id) },
                onClick = { if (selection.active) selection.toggle(id) else onPlay() },
            )
            .padding(start = 16.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // The check sits in the leading slot (the track number, or the thumbnail): the slot keeps its size and the title
        // does not move, so the row stays the same height whether it is selected or not.
        Box(contentAlignment = Alignment.Center) {
            Box(Modifier.alpha(if (selected) 0f else 1f)) { leading() }
            if (selected) Icon(StereoIcons.Check, contentDescription = "Selected", tint = AccentText, modifier = Modifier.size(SELECT_CHECK_SIZE))
        }
        Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
            Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis, color = if (current) AccentText else TextPrimary)
            if (!subtitle.isNullOrEmpty()) {
                Text(subtitle, maxLines = 1, overflow = TextOverflow.Ellipsis, color = TextSecondary, style = MaterialTheme.typography.bodySmall)
            }
        }
        trailing?.invoke()
        // While selecting the "⋮" is gone but its space is not, or the rows would shrink to the text height.
        if (selection.active) Spacer(Modifier.size(SongRowMenuSlot)) else {
            Box {
                StereoIconButton(StereoIcons.More, "Song options", { menu = true }, tint = TextSecondary)
                DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = Raised) {
                    QueueMenuItems(onDone = { menu = false }) { next -> queue.ids(listOf(id), listOfNotNull(song), next) }
                    DropdownMenuItem(text = { Text("Add to playlist…") }, onClick = { menu = false; adding = true })
                    DropdownMenuItem(text = { Text("Select") }, onClick = { menu = false; selection.toggle(id) })
                }
            }
        }
    }
}

/**
 * "⋮" for an album or artist. Items, in order: Play, Shuffle, Play next, Add to queue, Add to playlist, Favourite, then [extra]
 * (Go to artist, Select …). Songs are fetched only when an item is picked. Without [queueSongs] only the playlist item (and
 * [extra]) shows, for the places that have no song source yet.
 */
@Composable
fun AddAllMenuButton(
    label: String, menuText: String,
    /** More menu items after the standard ones: (text, action). */
    extra: List<Pair<String, () -> Unit>> = emptyList(),
    /** When given, the menu also offers Play, Shuffle, Play next and Add to queue for these songs (fetched on pick). */
    queueSongs: (suspend () -> List<Song>)? = null,
    queueCover: String? = null,
    source: PlaySource = PlaySource.Album,
    /** The album or artist's favourite: (kind, id, favourite now). Adds "Add to favourites" / "Remove from favourites". */
    favourite: Triple<StarKind, String, Boolean>? = null,
    /** (type, id) for "Start radio" ("artist" or "album"), right after Shuffle. */
    radioSeed: Pair<String, String>? = null,
    songIds: suspend () -> List<String>,
) {
    var menu by remember { mutableStateOf(false) }
    Box {
        StereoIconButton(StereoIcons.More, "$label options", { menu = true })
        AddAllMenu(menu, { menu = false }, label, menuText, extra, queueSongs, queueCover, source, favourite, radioSeed, songIds)
    }
}

/** The dropdown behind [AddAllMenuButton], for callers that open it from something else (a long-press); anchors to its parent Box. */
@Composable
fun AddAllMenu(
    expanded: Boolean, onDismiss: () -> Unit,
    label: String, menuText: String,
    extra: List<Pair<String, () -> Unit>> = emptyList(),
    queueSongs: (suspend () -> List<Song>)? = null,
    queueCover: String? = null,
    source: PlaySource = PlaySource.Album,
    favourite: Triple<StarKind, String, Boolean>? = null,
    radioSeed: Pair<String, String>? = null,
    songIds: suspend () -> List<String>,
) {
    val queue = rememberQueueActions()
    var adding by remember { mutableStateOf(false) }
    if (adding) AddToPlaylistDialog(label, onDismiss = { adding = false }, songIds = songIds)
    run {
        DropdownMenu(expanded, onDismissRequest = onDismiss, containerColor = Raised) {
            if (queueSongs != null) {
                DropdownMenuItem(text = { Text("Play") }, onClick = { onDismiss(); queue.playFetched(false, queueCover, source, queueSongs) })
                DropdownMenuItem(text = { Text("Shuffle") }, onClick = { onDismiss(); queue.playFetched(true, queueCover, source, queueSongs) })
                if (radioSeed != null) DropdownMenuItem(text = { Text("Start radio") }, onClick = { onDismiss(); queue.startRadio(radioSeed.first, radioSeed.second) })
                QueueMenuItems(onDone = onDismiss) { next -> queue.fetched(next, queueCover, queueSongs) }
            }
            DropdownMenuItem(text = { Text(menuText) }, onClick = { onDismiss(); adding = true })
            if (favourite != null) {
                val (kind, id, listed) = favourite
                val on = StarState.isStarred(id, listed)
                DropdownMenuItem(
                    text = { Text(if (on) "Remove from favourites" else "Add to favourites") },
                    onClick = { onDismiss(); queue.favourite(kind, listOf(id to on)) },
                )
            }
            extra.forEach { (text, action) -> DropdownMenuItem(text = { Text(text) }, onClick = { onDismiss(); action() }) }
        }
    }
}
