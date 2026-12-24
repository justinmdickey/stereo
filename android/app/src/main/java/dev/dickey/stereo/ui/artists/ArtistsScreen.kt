package dev.dickey.stereo.ui.artists

import androidx.compose.material3.OutlinedButton
import dev.dickey.stereo.ui.components.GroupMargin
import dev.dickey.stereo.ui.components.groupItem
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import dev.dickey.stereo.ui.components.AddAllMenu
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import dev.dickey.stereo.data.ArtistEntry
import dev.dickey.stereo.data.ArtistLetters
import dev.dickey.stereo.data.Load
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Track
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.heightIn
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.dickey.stereo.data.ArtistListSort
import dev.dickey.stereo.data.LibraryPopularity
import dev.dickey.stereo.data.Popularity
import dev.dickey.stereo.data.toPopularity
import dev.dickey.stereo.ui.UiPrefs
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import androidx.compose.foundation.combinedClickable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import dev.dickey.stereo.data.SongIds
import android.widget.Toast
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.QueueMapper
import dev.dickey.stereo.playback.PlaySource
import androidx.compose.ui.graphics.Color
import dev.dickey.stereo.ui.components.AddAllMenuButton
import dev.dickey.stereo.ui.components.SelectionActionBar
import dev.dickey.stereo.ui.components.StarKind
import dev.dickey.stereo.ui.components.StarState
import dev.dickey.stereo.data.shouldStar
import androidx.compose.ui.graphics.graphicsLayer
import dev.dickey.stereo.ui.components.PlayControls
import dev.dickey.stereo.ui.components.QueueMenuItems
import dev.dickey.stereo.ui.components.rememberQueueActions
import dev.dickey.stereo.ui.playlists.AddToPlaylistDialog
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.produceState
import androidx.compose.material3.TextButton
import androidx.compose.foundation.layout.size
import androidx.compose.ui.res.painterResource
import dev.dickey.stereo.R
import dev.dickey.stereo.ui.theme.Raised
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Artist
import dev.dickey.stereo.data.ArtistSection
import dev.dickey.stereo.data.ArtistSections
import dev.dickey.stereo.data.LoadViewModel
import dev.dickey.stereo.ui.components.AlbumTile
import dev.dickey.stereo.ui.components.InitialAvatar
import dev.dickey.stereo.ui.components.LoadView
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.TextSecondary

/** The artist list under Library → Artists: recent shelf, header (sort + grid/list), then the artists; A–Z also gets a letter scroller. */
@Composable
fun ArtistsScreen(onArtist: (String) -> Unit, showTitle: Boolean = true) {
    val container = LocalContainer.current
    val context = LocalContext.current
    val prefs = remember { UiPrefs.of(context) }
    var sort by remember { mutableStateOf(with(UiPrefs) { prefs.enum(UiPrefs.ARTISTS_SORT, ArtistListSort.AZ) }) }
    var grid by remember { mutableStateOf(prefs.getBoolean(UiPrefs.ARTISTS_GRID, true)) }
    var sortMenu by remember { mutableStateOf(false) }
    val vm = viewModel<LoadViewModel<List<ArtistSection>>>(key = "artists:${container.accountKey()}") {
        LoadViewModel { ArtistSections.from(container.requireClient().getArtists().index) }
    }
    val popModel = viewModel<LibraryPopularityModel>(key = "artists-popularity:${container.accountKey()}") {
        LibraryPopularityModel { container.radioApi.libraryPopularity().toPopularity() }
    }
    val recentModel = viewModel<LoadViewModel<List<Album>>>(key = "artists-recent:${container.accountKey()}") {
        // A failure just hides the shelf.
        LoadViewModel { runCatching { container.requireClient().getAlbumList2("recent", 40).album }.getOrDefault(emptyList()) }
    }
    val popularity by popModel.state.collectAsState()
    val recentState by recentModel.state.collectAsState()
    LaunchedEffect(sort) { if (sort == ArtistListSort.POPULAR) popModel.ensure() }
    val state by vm.state.collectAsState()
    LoadView(state, onRetry = vm::reload) { sections ->
        val all = remember(sections) { sections.flatMap { it.artists } }
        val az = sort == ArtistListSort.AZ
        val recent = remember(all, recentState) {
            ((recentState as? Load.Ready)?.value).orEmpty().let { ArtistLetters.recentArtists(it, all) }
        }
        val ordered = remember(all, sort, popularity) {
            if (az) ArtistLetters.sorted(all) else Popularity.sortArtists(all, sort, popularity)
        }
        // Letter headers only in the A–Z list; the grid is plain tiles.
        val entries = remember(ordered, az, grid) {
            if (az) ArtistLetters.entries(ordered, withHeaders = !grid) else ordered.map { ArtistEntry.Item(it) }
        }
        val firstIndex = remember(entries, az) { if (az) ArtistLetters.firstIndexByLetter(entries) else emptyMap() }
        val leading = (if (showTitle) 1 else 0) + (if (recent.isNotEmpty()) 1 else 0) + 1
        val gridState = rememberLazyGridState()
        val scope = rememberCoroutineScope()
        // Multi-select: long-press an artist to start; tapping ticks while it is on. Ids in pick order.
        val picked = remember { mutableStateListOf<String>() }
        val selecting = picked.isNotEmpty()
        val byId = remember(all) { all.associateBy { it.id } }
        val queue = rememberQueueActions()
        var addingPicked by remember { mutableStateOf(false) }
        BackHandler(enabled = selecting) { picked.clear() }
        fun toggle(id: String) { if (!picked.remove(id)) picked.add(id) }
        if (addingPicked) {
            val ids = picked.toList()
            AddToPlaylistDialog("${ids.size} artists", onDismiss = { addingPicked = false; picked.clear() }) { SongIds.artistsSongs(container.requireClient(), ids).map { it.id } }
        }
        Column(Modifier.fillMaxSize()) {
        if (selecting) {
            val states = picked.map { StarState.isStarred(it, byId[it]?.starred != null) }
            SelectionActionBar(
                count = picked.size, canSelectAll = picked.size < all.size,
                onSelectAll = { picked.clear(); picked.addAll(ordered.map { it.id }) },
                onClose = { picked.clear() },
                onPlay = { shuffle -> val ids = picked.toList(); picked.clear(); queue.playFetched(shuffle) { SongIds.artistsSongs(container.requireClient(), ids) } },
                onQueue = { next -> val ids = picked.toList(); picked.clear(); queue.fetched(next) { SongIds.artistsSongs(container.requireClient(), ids) } },
                onPlaylist = { addingPicked = true },
                favourite = (if (shouldStar(states)) "Add to favorites" else "Remove from favorites") to {
                    queue.favourite(StarKind.Artist, picked.toList().map { it to StarState.isStarred(it, byId[it]?.starred != null) })
                },
            )
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            // Round-photo tiles: 3 columns on a phone, more on wider screens; the avatar fills its cell (see ArtistTile).
            val gridWidth = maxWidth.value - 8f - (if (az) 36f else 8f)
            val cells = if (grid) GridCells.Fixed(ArtistLetters.gridColumns(gridWidth)) else GridCells.Fixed(1)
            LazyVerticalGrid(
                cells, Modifier.fillMaxSize(), state = gridState,
                contentPadding = PaddingValues(start = if (grid) 8.dp else 0.dp, end = if (az) 36.dp else if (grid) 8.dp else 0.dp, bottom = 16.dp),
                verticalArrangement = Arrangement.spacedBy(if (grid) 16.dp else 0.dp),
                horizontalArrangement = Arrangement.spacedBy(if (grid) 8.dp else 0.dp),
            ) {
                if (showTitle) item(key = "title", span = { GridItemSpan(maxLineSpan) }) {
                    Text("Artists", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(16.dp))
                }
                if (recent.isNotEmpty()) item(key = "recent", span = { GridItemSpan(maxLineSpan) }) {
                    RecentShelf(recent, onArtist)
                }
                item(key = "header", span = { GridItemSpan(maxLineSpan) }) {
                    Column(Modifier.padding(bottom = if (grid) 4.dp else 0.dp)) {
                        if (recent.isNotEmpty()) HorizontalDivider(Modifier.padding(horizontal = 16.dp), color = Track)
                        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text("All artists", style = MaterialTheme.typography.titleMedium)
                            Text("  ${all.size}", fontSize = 14.sp, color = TextMuted)
                            Spacer(Modifier.weight(1f))
                            Box {
                                OutlinedButton(onClick = { sortMenu = true }, border = androidx.compose.foundation.BorderStroke(1.dp, Track)) {
                                    Icon(StereoIcons.Sort, contentDescription = null, tint = TextSecondary, modifier = Modifier.size(16.dp))
                                    Text("  ${sort.label}", color = TextSecondary, fontSize = 13.sp)
                                }
                                DropdownMenu(sortMenu, onDismissRequest = { sortMenu = false }, containerColor = Raised) {
                                    ArtistListSort.entries.forEach { option ->
                                        DropdownMenuItem(
                                            text = { Text(option.label, color = if (option == sort) AccentText else TextPrimary) },
                                            onClick = { sortMenu = false; sort = option; with(UiPrefs) { prefs.putEnum(UiPrefs.ARTISTS_SORT, option) } },
                                        )
                                    }
                                }
                            }
                            StereoIconButton(
                                if (grid) StereoIcons.ListView else StereoIcons.GridView,
                                if (grid) "Show as list" else "Show as grid",
                                { grid = !grid; prefs.edit().putBoolean(UiPrefs.ARTISTS_GRID, grid).apply() },
                                tint = TextSecondary, size = 44.dp,
                            )
                        }
                    }
                }
                itemsIndexed(
                    entries,
                    key = { _, it -> if (it is ArtistEntry.Header) "h-${it.letter}" else (it as ArtistEntry.Item).artist.id },
                    span = { _, it -> if (it is ArtistEntry.Header || !grid) GridItemSpan(maxLineSpan) else GridItemSpan(1) },
                ) { i, entry ->
                    when (entry) {
                        is ArtistEntry.Header ->
                            Text(entry.letter, color = AccentText, style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(start = 16.dp, top = 12.dp, bottom = 4.dp))
                        is ArtistEntry.Item -> {
                            val artist = entry.artist
                            val tap: (String) -> Unit = { if (selecting) toggle(it) else onArtist(it) }
                            if (grid) ArtistTile(artist, tap, onArtist, selecting, artist.id in picked) { toggle(artist.id) }
                            else {
                                val listens = if (sort == ArtistListSort.POPULAR) Popularity.artistListens(artist, popularity) else null
                                // One group per letter, or one for the whole list when it is not by letter.
                                val first = entries.getOrNull(i - 1) !is ArtistEntry.Item
                                val last = entries.getOrNull(i + 1) !is ArtistEntry.Item
                                Box(Modifier.padding(horizontal = GroupMargin).groupItem(first, last)) { ArtistRow(artist, tap, subtitle = listens?.let { "${Popularity.compact(it)} listens" }, onArtist = onArtist, selecting = selecting, selected = artist.id in picked) { toggle(artist.id) } }
                            }
                        }
                    }
                }
            }
            if (az) AlphabetScroller(
                present = firstIndex.keys,
                onLetter = { letter ->
                    ArtistLetters.jumpIndex(letter, firstIndex)?.let { i -> scope.launch { gridState.scrollToItem(leading + i) } }
                },
                modifier = Modifier.align(Alignment.CenterEnd),
            )
        }
        }
    }
}

/** One horizontal row of round recently-played artists. */
@Composable
private fun RecentShelf(artists: List<Artist>, onArtist: (String) -> Unit) {
    Column {
        Text("Recently played", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(start = 16.dp, top = 8.dp, bottom = 8.dp))
        LazyRow(contentPadding = PaddingValues(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(artists, key = { it.id }) { artist ->
                Column(
                    Modifier.width(80.dp).clickable { onArtist(artist.id) }.padding(vertical = 4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    InitialAvatar(artist.name, artist.coverArt, size = 72.dp, sizePx = 220)
                    Text(artist.name, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp, color = TextSecondary, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 4.dp))
                }
            }
        }
        Spacer(Modifier.height(8.dp))
    }
}

/** The artist's "⋮": Play, Shuffle, Start radio, Play next, Add to queue, Add to playlist, Favourite, and Go to artist when [onArtist] is given. */
@Composable
fun ArtistMenuButton(artist: Artist, onArtist: ((String) -> Unit)? = null, modifier: Modifier = Modifier) {
    val container = LocalContainer.current
    Box(modifier) {
        AddAllMenuButton(
            artist.name, "Add to playlist…",
            extra = listOfNotNull(onArtist?.let { go -> "Go to artist" to { go(artist.id) } }),
            queueSongs = { SongIds.artistSongs(container.requireClient(), artist.id) },
            queueCover = artist.coverArt,
            source = PlaySource.Artist(artist.name),
            favourite = Triple(StarKind.Artist, artist.id, artist.starred != null),
            radioSeed = "artist" to artist.id,
        ) { SongIds.artist(container.requireClient(), artist.id) }
    }
}

/** Grid cell: round image filling the cell width, name centred below. Tap opens (ticks while selecting); long-press opens the menu, whose "Select" starts multi-select. */
@Composable
private fun ArtistTile(artist: Artist, onClick: (String) -> Unit, onArtist: (String) -> Unit, selecting: Boolean, selected: Boolean, onSelect: () -> Unit) {
    val container = LocalContainer.current
    val haptic = LocalHapticFeedback.current
    var menu by remember { mutableStateOf(false) }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val avatar = maxWidth - 8.dp
        Column(
            Modifier.fillMaxWidth().combinedClickable(
                onLongClick = { haptic.performHapticFeedback(HapticFeedbackType.LongPress); if (selecting) onSelect() else menu = true },
            ) { onClick(artist.id) }.padding(horizontal = 4.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(contentAlignment = Alignment.Center) {
                InitialAvatar(artist.name, artist.coverArt, size = avatar, sizePx = 360)
                if (selected) Box(Modifier.size(avatar).clip(CircleShape).background(Accent.copy(alpha = 0.45f)), contentAlignment = Alignment.Center) {
                    Icon(StereoIcons.Check, contentDescription = "Selected", tint = OnAccent, modifier = Modifier.size(32.dp))
                }
            }
            Text(artist.name, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center, fontSize = 13.sp, modifier = Modifier.fillMaxWidth().padding(top = 6.dp))
        }
        // The same menu as the list row's "⋮", plus Select; anchored to the tile.
        AddAllMenu(
            menu, { menu = false }, artist.name, "Add to playlist…",
            extra = listOf("Go to artist" to { onArtist(artist.id) }, "Select" to onSelect),
            queueSongs = { SongIds.artistSongs(container.requireClient(), artist.id) },
            queueCover = artist.coverArt,
            source = PlaySource.Artist(artist.name),
            favourite = Triple(StarKind.Artist, artist.id, artist.starred != null),
            radioSeed = "artist" to artist.id,
        ) { SongIds.artist(container.requireClient(), artist.id) }
    }
}

/**
 * Contacts-style # A–Z column: tap or drag to jump; a bubble shows the letter while the finger is down. The strip is 27 equal
 * slots over its measured height and the letter comes from the pointer y over that same height, so the letter under the finger
 * is the one chosen. When 27 letters don't fit, only every Nth is drawn (dots between); the rest still map by position.
 */
@Composable
private fun AlphabetScroller(present: Set<String>, onLetter: (String) -> Unit, modifier: Modifier = Modifier) {
    var active by remember { mutableStateOf<String?>(null) }
    var heightPx by remember { mutableFloatStateOf(0f) }
    val currentOnLetter by rememberUpdatedState(onLetter)
    val haptic = LocalHapticFeedback.current
    val density = LocalDensity.current
    val letters = ArtistLetters.LETTERS
    val stride = ArtistLetters.stride(heightPx, with(density) { ArtistLetters.MIN_SLOT_DP.dp.toPx() })
    Box(modifier.fillMaxHeight().padding(top = 8.dp, bottom = 16.dp)) {
        Column(
            Modifier.align(Alignment.CenterEnd).width(44.dp).fillMaxHeight()
                .onSizeChanged { heightPx = it.height.toFloat() }
                .pointerInput(Unit) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        var last: String? = null
                        fun hit(y: Float) {
                            val l = ArtistLetters.letterAt(y, size.height.toFloat())
                            active = l
                            if (l != last) {
                                if (last != null) haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                last = l; currentOnLetter(l)
                            }
                        }
                        hit(down.position.y)
                        down.consume()
                        do {
                            val event = awaitPointerEvent()
                            event.changes.firstOrNull()?.let { hit(it.position.y); it.consume() }
                        } while (event.changes.any { it.pressed })
                        active = null
                    }
                },
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            letters.forEachIndexed { i, l ->
                Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                    ArtistLetters.slotLabel(i, stride)?.let { label ->
                        Text(
                            label, fontSize = 11.sp, fontWeight = FontWeight.Medium, maxLines = 1, softWrap = false,
                            modifier = Modifier.wrapContentHeight(unbounded = true),
                            color = when { l == active -> AccentText; label == "\u2022" -> Track; l in present -> TextPrimary; else -> Track },
                        )
                    }
                }
            }
        }
        active?.let { letter ->
            val slot = if (heightPx > 0f) heightPx / letters.size else 0f
            val centre = slot * (letters.indexOf(letter) + 0.5f)
            Box(
                Modifier.align(Alignment.TopEnd)
                    .offset(x = (-52).dp, y = with(density) { centre.toDp() } - 28.dp)
                    .size(56.dp).clip(CircleShape).background(Accent),
                contentAlignment = Alignment.Center,
            ) { Text(letter, color = OnAccent, fontSize = 26.sp, fontWeight = FontWeight.Bold) }
        }
    }
}

/** Fetches library-wide listens once, on demand; a failure leaves [state] null so callers fall back to A–Z. */
class LibraryPopularityModel(private val fetch: suspend () -> LibraryPopularity) : ViewModel() {
    private val _state = MutableStateFlow<LibraryPopularity?>(null)
    val state: StateFlow<LibraryPopularity?> = _state.asStateFlow()
    private var started = false

    fun ensure() {
        if (started) return
        started = true
        viewModelScope.launch {
            try { _state.value = fetch() } catch (e: CancellationException) { throw e } catch (_: Exception) { started = false }
        }
    }
}

@Composable
fun ArtistRow(
    artist: Artist, onClick: (String) -> Unit, subtitle: String? = null, onArtist: ((String) -> Unit)? = onClick,
    selecting: Boolean = false, selected: Boolean = false, onLongClick: (() -> Unit)? = null,
) {
    val secondary = subtitle ?: artist.albumCount?.let { if (it == 1) "1 album" else "$it albums" }
    Row(
        Modifier.fillMaxWidth()
            .background(if (selected) Accent.copy(alpha = 0.14f) else Color.Transparent)
            .combinedClickable(onLongClick = onLongClick) { onClick(artist.id) }
            .padding(start = 16.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // The check replaces nothing: it sits over the avatar, so a selected row is the same height and layout.
        Box(contentAlignment = Alignment.Center) {
            InitialAvatar(artist.name, artist.coverArt)
            if (selected) Box(Modifier.size(44.dp).clip(CircleShape).background(Accent.copy(alpha = 0.55f)), contentAlignment = Alignment.Center) {
                Icon(StereoIcons.Check, contentDescription = "Selected", tint = OnAccent, modifier = Modifier.size(20.dp))
            }
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(artist.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (secondary != null) Text(secondary, maxLines = 1, color = TextSecondary, style = MaterialTheme.typography.bodySmall)
        }
        // The menu's space stays while selecting, so the row keeps its height.
        if (selecting) Spacer(Modifier.size(48.dp)) else ArtistMenuButton(artist, onArtist)
    }
}

@Composable
fun ArtistScreen(artistId: String, onAlbum: (String) -> Unit) {
    val container = LocalContainer.current
    val vm = viewModel<LoadViewModel<Artist>>(key = "artist:$artistId:${container.accountKey()}") {
        LoadViewModel { container.requireClient().getArtist(artistId) }
    }
    val state by vm.state.collectAsState()
    LoadView(state, onRetry = vm::reload) { artist ->
        // ListenBrainz listen counts per album title, fetched once the "Most popular" sort is chosen.
        val wantPopular = AlbumSortChoice.current == AlbumSort.POPULAR
        val listens by produceState<Map<String, Long>>(emptyMap(), artist.id, wantPopular) {
            if (wantPopular) value = runCatching {
                popularityByTitle(container.radioApi.popularity(artist.name, artist.musicBrainzId).albums.map { it.name to it.listens })
            }.getOrDefault(emptyMap())
        }
        val albums = artist.album.sortedFor(AlbumSortChoice.current, listens)
        // Album multi-select: on from "Select albums" in the menu or a long-press on a tile.
        var selecting by remember { mutableStateOf(false) }
        val picked = remember { mutableStateListOf<String>() }
        var adding by remember { mutableStateOf(false) }
        var queueMenu by remember { mutableStateOf(false) }
        val queue = rememberQueueActions()
        val context = LocalContext.current
        // Play / Shuffle for the whole catalogue: every album's songs are fetched first (in parallel, newest album first),
        // then playback starts; the Play button shows a spinner meanwhile. shuffle = null follows the standing choice.
        var loadingPlay by remember { mutableStateOf(false) }
        fun playArtist(shuffle: Boolean?) {
            if (loadingPlay) return
            loadingPlay = true
            container.uiScope.launch {
                try {
                    val client = container.requireClient()
                    val entries = QueueMapper.entries(SongIds.artistPlaySongs(client, artist.album), artist.coverArt, client)
                    val source = PlaySource.Artist(artist.name)
                    when {
                        entries.isEmpty() -> Toast.makeText(context, "Nothing to play", Toast.LENGTH_SHORT).show()
                        shuffle == null -> container.playback.playAll(entries, source)
                        else -> container.playback.play(entries, if (shuffle) entries.indices.random() else 0, shuffle, source)
                    }
                } catch (e: Exception) {
                    if (e is CancellationException) throw e
                    Toast.makeText(context, AuthRepository.describe(e), Toast.LENGTH_SHORT).show()
                } finally {
                    loadingPlay = false
                }
            }
        }
        fun stop() { selecting = false; picked.clear() }
        BackHandler(enabled = selecting) { stop() }
        if (adding) {
            val ids = albums.map { it.id }.filter { it in picked }
            AddToPlaylistDialog("${ids.size} albums", onDismiss = { adding = false; stop() }) { SongIds.albums(container.requireClient(), ids) }
        }
        Column(Modifier.fillMaxSize()) {
        if (selecting) {
            val ids = albums.map { it.id }.filter { it in picked }
            val states = ids.map { id -> StarState.isStarred(id, albums.firstOrNull { it.id == id }?.starred != null) }
            SelectionActionBar(
                count = picked.size, canSelectAll = picked.size < albums.size,
                onSelectAll = { picked.clear(); picked.addAll(albums.map { it.id }) },
                onClose = ::stop,
                onPlay = { shuffle -> queue.playFetched(shuffle) { SongIds.albumsSongs(container.requireClient(), ids) }; stop() },
                onQueue = { next -> queue.fetched(next) { SongIds.albumsSongs(container.requireClient(), ids) }; stop() },
                onPlaylist = { adding = true },
                favourite = (if (shouldStar(states)) "Add to favorites" else "Remove from favorites") to {
                    queue.favourite(StarKind.Album, ids.zip(states))
                },
            )
        }
        LazyVerticalGrid(
            GridCells.Fixed(2), Modifier.fillMaxSize(),
            contentPadding = PaddingValues(16.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(span = { GridItemSpan(2) }) {
                Column {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        InitialAvatar(artist.name, artist.coverArt, size = 64.dp)
                        Spacer(Modifier.width(16.dp))
                        Text(artist.name, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.weight(1f))
                        // The same menu as in the Artists list, minus "Go to artist" (this is the artist), plus Select albums.
                        AddAllMenuButton(
                            artist.name, "Add to playlist…",
                            extra = listOf("Select albums" to { selecting = true }),
                            queueSongs = { SongIds.artistPlaySongs(container.requireClient(), artist.album) },
                            queueCover = artist.coverArt,
                            source = PlaySource.Artist(artist.name),
                            favourite = Triple(StarKind.Artist, artist.id, artist.starred != null),
                            radioSeed = "artist" to artist.id,
                        ) { SongIds.artistPlaySongs(container.requireClient(), artist.album).map { it.id } }
                    }
                    if (artist.album.isNotEmpty()) PlayControls(onPlay = { playArtist(null) }, busy = loadingPlay)
                }
            }
            item(span = { GridItemSpan(2) }) { AlbumSortButton() }
            items(albums, key = { it.id }) { album ->
                AlbumTile(
                    album,
                    onClick = { if (selecting) { if (!picked.remove(album.id)) picked.add(album.id) } else onAlbum(album.id) },
                    selecting = selecting, selected = album.id in picked,
                    onLongClick = { if (!selecting) selecting = true; if (album.id !in picked) picked.add(album.id) },
                )
            }
        }
        }
    }
}

/** How an artist's albums are ordered. */
enum class AlbumSort(val label: String) {
    NEWEST("Newest"), POPULAR("Most popular"), OLDEST("Oldest"), MOST_PLAYED("Your most played"), RECENTLY_ADDED("Recently added"), NAME("A–Z"),
}

/** The chosen order, shared by every artist page for the rest of the session. */
object AlbumSortChoice {
    var current by mutableStateOf(AlbumSort.POPULAR)
}

@Composable
private fun AlbumSortButton() {
    var open by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { open = true }, border = androidx.compose.foundation.BorderStroke(1.dp, Track)) {
            Text("Sort: " + AlbumSortChoice.current.label, color = AccentText)
            Spacer(Modifier.width(4.dp))
            Icon(painterResource(R.drawable.ic_chevron_down), contentDescription = null, tint = AccentText, modifier = Modifier.size(18.dp))
        }
        DropdownMenu(open, onDismissRequest = { open = false }, containerColor = Raised) {
            AlbumSort.entries.forEach { sort ->
                DropdownMenuItem(
                    text = { Text(sort.label, color = if (sort == AlbumSortChoice.current) AccentText else MaterialTheme.colorScheme.onSurface) },
                    onClick = { AlbumSortChoice.current = sort; open = false },
                )
            }
        }
    }
}

/** Album titles as compared across Navidrome and ListenBrainz: no edition suffix, case, or punctuation. */
internal fun titleKey(name: String): String =
    name.lowercase().replace('’', '\'')
        .replace(Regex("""\s*[(\[][^)\]]*(edition|deluxe|remaster|version|anniversary|expanded|bonus)[^)\]]*[)\]]"""), "")
        .replace(Regex("[^\\p{L}\\p{N}]+"), "")

/** Listen counts keyed by [titleKey]; the larger count wins when two releases share a title. */
internal fun popularityByTitle(albums: List<Pair<String, Long>>): Map<String, Long> =
    albums.groupBy({ titleKey(it.first) }, { it.second }).mapValues { (_, v) -> v.max() }

internal fun List<Album>.sortedFor(sort: AlbumSort, listens: Map<String, Long> = emptyMap()): List<Album> {
    val byName = compareBy<Album> { it.name.lowercase() }
    return when (sort) {
        AlbumSort.NEWEST -> newestFirst()
        // Albums ListenBrainz doesn't know keep their newest-first order after the ranked ones.
        AlbumSort.POPULAR -> newestFirst().sortedByDescending { listens[titleKey(it.name)] ?: -1L }
        AlbumSort.OLDEST -> sortedWith(compareBy<Album> { it.year ?: Int.MAX_VALUE }.then(byName))
        AlbumSort.MOST_PLAYED -> sortedWith(compareByDescending<Album> { it.playCount ?: 0 }.then(byName))
        // ISO-8601 timestamps sort correctly as strings; albums without one go last.
        AlbumSort.RECENTLY_ADDED -> sortedWith(compareByDescending<Album> { it.created ?: "" }.then(byName))
        AlbumSort.NAME -> sortedWith(byName)
    }
}

/** Albums by year, newest first; undated ones last, then by name. */
internal fun List<Album>.newestFirst(): List<Album> =
    sortedWith(compareByDescending<Album> { it.year ?: Int.MIN_VALUE }.thenBy { it.name.lowercase() })
