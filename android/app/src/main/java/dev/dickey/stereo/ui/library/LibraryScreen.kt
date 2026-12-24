package dev.dickey.stereo.ui.library

import androidx.compose.material3.OutlinedButton
import dev.dickey.stereo.ui.components.LineButton
import dev.dickey.stereo.ui.components.groupRowIn
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import dev.dickey.stereo.data.LibraryPopularity
import dev.dickey.stereo.data.Popularity
import dev.dickey.stereo.data.toPopularity
import dev.dickey.stereo.ui.UiPrefs
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Motion
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Genre
import dev.dickey.stereo.data.GenreClean
import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.data.AlbumPaging
import dev.dickey.stereo.data.AlbumSort
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.LoadViewModel
import dev.dickey.stereo.data.Swatches
import dev.dickey.stereo.ui.artists.ArtistsScreen
import dev.dickey.stereo.ui.components.AlbumRow
import dev.dickey.stereo.ui.components.AlbumTile
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.components.LoadView
import dev.dickey.stereo.ui.mixes.bgColor
import dev.dickey.stereo.ui.mixes.fgColor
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
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

private val chips = listOf("Artists", "Albums", "Genres")

/** The Library tab: Artists | Albums | Genres. */
@Composable
fun LibraryScreen(onArtist: (String) -> Unit, onAlbum: (String) -> Unit, onGenre: (String) -> Unit) {
    val context = LocalContext.current
    // The server's genre cleanup: the cache is read and the server asked in the background (at most every 10 minutes);
    // the genre views rebuild when the version changes.
    val genreRepo = LocalContainer.current.genres
    LaunchedEffect(Unit) { genreRepo.refreshIfStale() }
    // Remembered across launches and tab taps (a tab tap pops the back stack, which drops rememberSaveable state).
    val prefs = remember { UiPrefs.of(context) }
    var chip by remember { mutableIntStateOf(prefs.getInt(UiPrefs.LIBRARY_TAB, 0).coerceIn(0, chips.lastIndex)) }
    Column(Modifier.fillMaxSize()) {
        Text("Library", fontSize = 30.sp, fontWeight = FontWeight.Bold, color = TextPrimary, modifier = Modifier.padding(start = 20.dp, top = 16.dp, end = 20.dp))
        Row(Modifier.padding(horizontal = 20.dp, vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            chips.forEachIndexed { i, label -> LibraryChip(label, selected = i == chip) { chip = i; prefs.edit().putInt(UiPrefs.LIBRARY_TAB, i).apply() } }
        }
        Box(Modifier.weight(1f)) {
            AnimatedContent(
                chip, Modifier.fillMaxSize(),
                transitionSpec = { fadeIn(tween(Motion.STANDARD, easing = Motion.Enter)) togetherWith fadeOut(tween(Motion.QUICK)) },
                label = "libraryChip",
            ) { page ->
                when (page) {
                    0 -> ArtistsScreen(onArtist, showTitle = false)
                    1 -> AlbumsTab(onAlbum)
                    else -> GenresTab(onGenre)
                }
            }
        }
    }
}

@Composable
private fun LibraryChip(label: String, selected: Boolean, onClick: () -> Unit) {
    val fill by animateColorAsState(if (selected) Accent else Color.Transparent, tween(Motion.QUICK), label = "chipFill")
    val line by animateColorAsState(if (selected) Accent else Track, tween(Motion.QUICK), label = "chipLine")
    val ink by animateColorAsState(if (selected) OnAccent else TextPrimary, tween(Motion.QUICK), label = "chipInk")
    Box(
        Modifier.heightIn(min = 44.dp).clickable(role = Role.Tab, onClickLabel = "Show $label", onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier.height(34.dp).clip(RoundedCornerShape(17.dp))
                .background(fill)
                .border(BorderStroke(1.dp, line), RoundedCornerShape(17.dp))
                .padding(horizontal = 16.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(label, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = ink)
        }
    }
}

// ---- Albums ----

data class AlbumPageState(
    val albums: List<Album> = emptyList(),
    val sort: AlbumSort = AlbumSort.RECENT,
    val loading: Boolean = false,
    val end: Boolean = false,
    val error: String? = null,
)

/** Pages through getAlbumList2 with an offset, restarting when the sort changes. */
class AlbumPager(
    private val client: () -> SubsonicClient?,
    initialSort: AlbumSort = AlbumSort.RECENT,
    /** Library-wide listens for "Most popular"; null when the radio backend can't be reached. */
    private val popularity: suspend () -> LibraryPopularity? = { null },
) : ViewModel() {
    private val _state = MutableStateFlow(AlbumPageState(sort = initialSort))
    val state: StateFlow<AlbumPageState> = _state.asStateFlow()
    private var generation = 0

    init { loadMore() }

    fun setSort(sort: AlbumSort) {
        if (sort == _state.value.sort) return
        generation++
        _state.value = AlbumPageState(sort = sort)
        loadMore()
    }

    fun loadMore() {
        val s = _state.value
        if (s.loading || s.end) return
        _state.update { it.copy(loading = true, error = null) }
        val gen = generation
        viewModelScope.launch {
            try {
                if (s.sort.isPopular) {
                    val api = client() ?: error("Not signed in")
                    val all = ArrayList<Album>()
                    while (true) {
                        val page = api.getAlbumList2(s.sort.type, AlbumPaging.BULK_PAGE, offset = all.size).album
                        all += page
                        if (page.size < AlbumPaging.BULK_PAGE) break
                    }
                    val ranked = Popularity.sortAlbums(all.distinctBy { it.id }, runCatching { popularity() }.getOrNull())
                    if (gen == generation) _state.update { it.copy(albums = ranked, loading = false, end = true) }
                    return@launch
                }
                val api = client() ?: error("Not signed in")
                val page = api.getAlbumList2(s.sort.type, AlbumPaging.PAGE, offset = s.albums.size, fromYear = s.sort.fromYear, toYear = s.sort.toYear).album
                if (gen != generation) return@launch
                _state.update { cur -> cur.copy(albums = (cur.albums + page).distinctBy { it.id }, loading = false, end = page.size < AlbumPaging.PAGE) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (gen == generation) _state.update { it.copy(loading = false, error = AuthRepository.describe(e)) }
            }
        }
    }
}

@Composable
private fun AlbumsTab(onAlbum: (String) -> Unit) {
    val container = LocalContainer.current
    val context = LocalContext.current
    val prefs = remember { UiPrefs.of(context) }
    val pager = viewModel<AlbumPager>(key = "library-albums:${container.accountKey()}") {
        AlbumPager(
            { container.client() },
            with(UiPrefs) { prefs.enum(UiPrefs.ALBUMS_SORT, AlbumSort.RECENT) },
            { container.radioApi.libraryPopularity().toPopularity() },
        )
    }
    val state by pager.state.collectAsState()
    val grid = rememberLazyGridState()
    NearEnd(grid, state, pager::loadMore)
    var sortMenu by remember { mutableStateOf(false) }
    var asGrid by remember { mutableStateOf(prefs.getBoolean(UiPrefs.ALBUMS_GRID, true)) }

    // Covers grow with the screen: 150 dp minimum (two columns on a 360 dp phone, about 160 dp wide), 12 dp between them.
    LazyVerticalGrid(
        if (asGrid) GridCells.Adaptive(150.dp) else GridCells.Fixed(1), Modifier.fillMaxSize(), state = grid,
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(if (asGrid) 12.dp else 0.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) {
                    OutlinedButton(onClick = { sortMenu = true }, border = androidx.compose.foundation.BorderStroke(1.dp, Track)) {
                        Icon(StereoIcons.Sort, contentDescription = null, tint = TextSecondary, modifier = Modifier.size(16.dp))
                        Text("  Sort: ${state.sort.label}", color = TextSecondary, fontSize = 13.sp)
                    }
                    DropdownMenu(sortMenu, onDismissRequest = { sortMenu = false }, containerColor = Raised) {
                        AlbumSort.entries.forEach { sort ->
                            DropdownMenuItem(
                                text = { Text(sort.label, color = if (sort == state.sort) AccentText else TextPrimary) },
                                onClick = { sortMenu = false; pager.setSort(sort); with(UiPrefs) { prefs.putEnum(UiPrefs.ALBUMS_SORT, sort) } },
                            )
                        }
                    }
                }
                if (state.albums.isNotEmpty()) Text(AlbumPaging.countText(state.albums.size, state.end), fontSize = 14.sp, color = TextMuted)
                StereoIconButton(
                    if (asGrid) StereoIcons.ListView else StereoIcons.GridView,
                    if (asGrid) "Show as list" else "Show as grid",
                    { asGrid = !asGrid; prefs.edit().putBoolean(UiPrefs.ALBUMS_GRID, asGrid).apply() },
                    tint = TextSecondary, size = 44.dp,
                )
            }
        }
        itemsIndexed(state.albums, key = { _, it -> it.id }) { i, it ->
            if (asGrid) AlbumTile(it, onClick = { onAlbum(it.id) })
            else Box(Modifier.groupRowIn(16.dp, i, state.albums.size)) { AlbumRow(it, onClick = { onAlbum(it.id) }) }
        }
        if (state.loading || state.error != null || (state.albums.isEmpty() && state.end)) {
            item(span = { GridItemSpan(maxLineSpan) }) {
                Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) {
                    when {
                        state.error != null -> Column(horizontalAlignment = Alignment.CenterHorizontally) {
                            Text(state.error.orEmpty(), color = TextSecondary, textAlign = TextAlign.Center)
                            LineButton("Try again", pager::loadMore)
                        }
                        state.loading -> CircularProgressIndicator(color = AccentText, modifier = Modifier.size(28.dp))
                        else -> Text("No albums yet.", color = TextSecondary)
                    }
                }
            }
        }
    }
}

/** Calls [loadMore] when the grid is scrolled close to the end of what is loaded. */
@Composable
private fun NearEnd(grid: LazyGridState, state: AlbumPageState, loadMore: () -> Unit) {
    LaunchedEffect(grid, state.albums.size, state.loading, state.end, state.error) {
        if (state.error != null) return@LaunchedEffect
        snapshotFlow { grid.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0 }.collect { last ->
            // The first grid item is the sort row, so album n sits at index n + 1.
            if (AlbumPaging.shouldLoadMore(last - 1, state.albums.size, state.loading, state.end)) loadMore()
        }
    }
}

// ---- Genres ----

@Composable
private fun GenresTab(onGenre: (String) -> Unit) {
    val container = LocalContainer.current
    val vm = viewModel<LoadViewModel<List<Genre>>>(key = "genres:${container.accountKey()}") {
        LoadViewModel {
            container.genres.load() // the cached cleaned genres, so the first draw is already clean
            container.requireClient().getGenres().filter { it.value.isNotBlank() }
        }
    }
    val state by vm.state.collectAsState()
    val store by container.genres.store.collectAsState()
    val context = LocalContext.current
    val prefs = remember { UiPrefs.of(context) }
    var cards by remember { mutableStateOf(prefs.getBoolean(UiPrefs.GENRES_CARDS, true)) }
    LoadView(state, onRetry = vm::reload) { raw ->
        // cleaned and grouped when the server has its genres, the raw tags otherwise
        val genres = remember(raw, store) { GenreClean.viewList(store, raw) }
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 4.dp).heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(if (cards) "Most songs first" else "Related genres sit together", fontSize = 13.sp, color = TextSecondary, modifier = Modifier.weight(1f))
                Text("${genres.size} genres", fontSize = 14.sp, color = TextMuted)
                StereoIconButton(
                    if (cards) StereoIcons.GraphView else StereoIcons.GridView,
                    if (cards) "Show the genre map" else "Show genre cards",
                    { cards = !cards; prefs.edit().putBoolean(UiPrefs.GENRES_CARDS, cards).apply() },
                    tint = TextSecondary, size = 44.dp,
                )
            }
            if (!cards && genres.isNotEmpty()) GenreMapView(genres, store, onGenre)
            else LazyVerticalGrid(
                GridCells.Fixed(2), Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 16.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (genres.isEmpty()) item(span = { GridItemSpan(2) }) { Text("No genres tagged in this library.", color = TextSecondary, modifier = Modifier.padding(16.dp)) }
                items(genres, key = { it.value }) { GenreTile(it) { onGenre(it.value) } }
            }
        }
    }
}

@Composable
private fun GenreTile(genre: Genre, onClick: () -> Unit) {
    val swatch = Swatches.forKey(genre.value)
    val round = (genre.value.hashCode() and 1) == 0
    val count = "${genre.songCount} songs · ${genre.albumCount} albums"
    Box(
        Modifier.fillMaxWidth().height(84.dp).clip(RoundedCornerShape(8.dp)).background(swatch.bgColor())
            .clickable(onClickLabel = "Open ${genre.value}", onClick = onClick)
            .semantics(mergeDescendants = true) { contentDescription = "${genre.value}, $count" },
    ) {
        Box(
            Modifier.align(Alignment.BottomEnd).offset(18.dp, 18.dp).size(70.dp).graphicsLayer { rotationZ = 18f }
                .clip(if (round) CircleShape else RoundedCornerShape(8.dp)).background(swatch.fgColor()),
        )
        Column(Modifier.fillMaxSize().padding(12.dp), verticalArrangement = Arrangement.SpaceBetween) {
            Text(genre.value, fontSize = 16.sp, fontWeight = FontWeight.Bold, color = TextPrimary, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
            Text(count, fontSize = 11.sp, color = TextPrimary.copy(alpha = 0.7f), maxLines = 1)
        }
    }
}
