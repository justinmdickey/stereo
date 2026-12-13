package dev.dickey.stereo.ui.shell

import dev.dickey.stereo.ui.theme.ScrimBase
import androidx.compose.ui.graphics.vector.ImageVector
import dev.dickey.stereo.ui.theme.StereoIcons
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.AnimatedContentScope
import androidx.compose.animation.AnimatedContentTransitionScope
import androidx.compose.animation.EnterExitState
import androidx.compose.animation.core.animateFloat
import androidx.compose.ui.draw.drawWithContent
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavGraphBuilder
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import dev.dickey.stereo.ui.theme.Motion
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.navigation.NavDestination.Companion.hierarchy
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.NavType
import androidx.navigation.navArgument
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.R
import dev.dickey.stereo.data.TimeFormat
import dev.dickey.stereo.playback.PlayerState
import dev.dickey.stereo.ui.components.swipeToSkip
import dev.dickey.stereo.ui.album.AlbumScreen
import dev.dickey.stereo.ui.artists.ArtistScreen
import dev.dickey.stereo.ui.library.GenreScreen
import dev.dickey.stereo.ui.library.LibraryScreen
import dev.dickey.stereo.ui.mixes.MixScreen
import dev.dickey.stereo.ui.mixes.MixesScreen
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.home.HomeScreen
import dev.dickey.stereo.ui.stats.ItemStatsScreen
import dev.dickey.stereo.ui.stats.StatsNav
import dev.dickey.stereo.ui.stats.StatsScreen
import dev.dickey.stereo.ui.stats.TopListScreen
import dev.dickey.stereo.ui.wrapped.WrappedScreen
import dev.dickey.stereo.ui.nowplaying.NowPlayingScreen
import dev.dickey.stereo.ui.playlists.PlaylistScreen
import dev.dickey.stereo.ui.playlists.PlaylistsScreen
import dev.dickey.stereo.ui.radio.RadioScreen
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.dickey.stereo.ui.search.SearchScreen
import dev.dickey.stereo.ui.settings.SettingsScreen
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.MiniPlayerRadius
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track
import dev.dickey.stereo.update.UpdateState

private object Route {
    const val HOME = "home"
    const val LIBRARY = "library"
    const val RADIO = "radio"
    const val SEARCH = "search"
    const val PLAYLISTS = "playlists"
    const val ARTIST = "artist/{id}"
    const val ALBUM = "album/{id}"
    const val PLAYLIST = "playlist/{id}"
    const val AI_PLAYLIST = "ai-playlist"
    const val DISCOVER = "discover"
    const val REQUESTS = "requests"
    const val REQUEST_ARTIST = "request-artist/{mbid}"
    const val MIXES = "mixes"
    const val MIX = "mix/{id}"
    const val GENRE = "genre/{name}"
    const val SETTINGS = "settings"
    const val STATS = "stats"
    const val STATS_TOP = "stats/top/{kind}"
    const val STATS_ITEM = "stats/item/{kind}/{id}"
}

/** +1 when moving to a tab on the right, -1 to the left; null unless both ends are bottom tabs. */
private fun tabSlideDir(from: String?, to: String?): Int? {
    val a = tabs.indexOfFirst { it.route == from }
    val b = tabs.indexOfFirst { it.route == to }
    return if (a < 0 || b < 0 || a == b) null else if (b > a) 1 else -1
}

private fun <T> enterSpec() = tween<T>(Motion.PAGE, easing = Motion.Enter)
private fun <T> exitSpec() = tween<T>(Motion.EXIT, easing = Motion.Exit)

// The one motion language. Tab -> tab slides by direction. Everything else is a push (new page from the right,
// old page shifts left 28 % and dims) or its exact reverse (pop). Pages are opaque and never scale or fade.
private fun AnimatedContentTransitionScope<NavBackStackEntry>.pageEnter(): EnterTransition =
    tabSlideDir(initialState.destination.route, targetState.destination.route)
        ?.let { dir -> slideInHorizontally(enterSpec()) { w -> dir * w } }
        ?: slideInHorizontally(enterSpec()) { w -> w }

private fun AnimatedContentTransitionScope<NavBackStackEntry>.pageExit(): ExitTransition =
    tabSlideDir(initialState.destination.route, targetState.destination.route)
        ?.let { dir -> slideOutHorizontally(enterSpec()) { w -> -dir * w } }
        ?: slideOutHorizontally(enterSpec()) { w -> -(w * Motion.PARALLAX).toInt() }

private fun AnimatedContentTransitionScope<NavBackStackEntry>.pagePopEnter(): EnterTransition =
    tabSlideDir(initialState.destination.route, targetState.destination.route)
        ?.let { dir -> slideInHorizontally(exitSpec()) { w -> dir * w } }
        ?: slideInHorizontally(exitSpec()) { w -> -(w * Motion.PARALLAX).toInt() }

private fun AnimatedContentTransitionScope<NavBackStackEntry>.pagePopExit(): ExitTransition =
    tabSlideDir(initialState.destination.route, targetState.destination.route)
        ?.let { dir -> slideOutHorizontally(exitSpec()) { w -> -dir * w } }
        ?: slideOutHorizontally(exitSpec()) { w -> w }

/**
 * Every page: an opaque Background, plus a scrim that fades in while another page covers it (driven by the same
 * transition, so it follows the back gesture too).
 */
@Composable
private fun AnimatedContentScope.Page(content: @Composable () -> Unit) {
    val dim by transition.animateFloat(transitionSpec = { tween(Motion.PAGE, easing = Motion.Enter) }, label = "pageDim") {
        if (it == EnterExitState.PostExit) Motion.DIM else 0f
    }
    Box(
        Modifier.fillMaxSize().background(Background).drawWithContent {
            drawContent()
            if (dim > 0f) drawRect(ScrimBase.copy(alpha = dim))
        },
    ) { content() }
}

/** Route arguments that are free text (genre names, mix ids like "genre:Indie rock") are URL-encoded. */
private fun encode(arg: String) = android.net.Uri.encode(arg)

private fun NavGraphBuilder.pageComposable(
    route: String,
    arguments: List<androidx.navigation.NamedNavArgument> = emptyList(),
    content: @Composable (NavBackStackEntry) -> Unit,
) = composable(route, arguments) { entry -> Page { content(entry) } }

private data class Tab(val route: String, val label: String, val icon: ImageVector)

private val tabs = listOf(
    Tab(Route.HOME, "Home", StereoIcons.Home),
    Tab(Route.LIBRARY, "Library", StereoIcons.Library),
    Tab(Route.SEARCH, "Search", StereoIcons.Search),
    Tab(Route.PLAYLISTS, "Playlists", StereoIcons.Playlists),
    Tab(Route.RADIO, "Radio", StereoIcons.Radio),
)

@Composable
fun MainShell() {
    val container = LocalContainer.current
    val nav = rememberNavController()
    val entry by nav.currentBackStackEntryAsState()
    val route = entry?.destination?.route
    val player by container.playback.state.collectAsState()
    // Now Playing is an overlay over the current page, not a route, so the page shows through while you swipe it away.
    var nowPlaying by rememberSaveable { mutableStateOf(false) }
    // A tap on the home-screen widget's art or title asks for Now Playing.
    val openRequested by container.openNowPlaying.collectAsState()
    LaunchedEffect(openRequested) {
        if (openRequested) { nowPlaying = true; container.openNowPlaying.value = false }
    }
    // A "Ready" notification (Open album / Play) asks for an album page; Play also starts it once the page is up.
    val openAlbum by container.openAlbum.collectAsState()
    LaunchedEffect(openAlbum) {
        val req = openAlbum ?: return@LaunchedEffect
        container.openAlbum.value = null
        nowPlaying = false
        nav.go("album/${req.id}")
        if (req.play) {
            try {
                val client = container.awaitClient() ?: return@LaunchedEffect
                val album = client.getAlbum(req.id)
                container.playback.play(dev.dickey.stereo.data.QueueMapper.entries(dev.dickey.stereo.data.SongIds.songOrder(album.song), album.artId, client))
            } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (_: Exception) {}
        }
    }
    // The tab you are "in". Detail screens (artist, album, playlist) don't belong to a route of their own, so the tab is
    // remembered from the last tab tap, and corrected whenever Back lands on a tab's root.
    var currentTab by rememberSaveable { mutableStateOf(Route.HOME) }
    LaunchedEffect(route) { if (tabs.any { it.route == route }) currentTab = route!! }
    // The Radio tab needs the optional, self-hosted radio server; without one it is hidden.
    val radioConfigured by container.radioPrefs.configured.collectAsState(initial = false)
    val visibleTabs = if (radioConfigured) tabs else tabs.filter { it.route != Route.RADIO }
    // Bumped on every Search tab tap so the search box takes focus and opens the keyboard.
    var searchFocus by rememberSaveable { mutableStateOf(0) }

    // Check for a new release when the app opens (UpdateManager rate-limits itself to once per 6 h).
    LaunchedEffect(Unit) { container.updates.checkIfDue() }
    // Songs added on the server to pinned playlists and albums download when the app opens.
    LaunchedEffect(Unit) { container.downloads.syncOnOpen() }
    // Listens waiting in the outbox go out, and the stats pack refreshes (once a day), when the app opens.
    LaunchedEffect(Unit) {
        try { container.playReporter.flush() } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (_: Exception) {}
        container.stats.refreshDaily()
    }
    // Wrapped is a full-screen overlay (like Now Playing): the period it shows ("2026" or "2026-11"), or null.
    var wrapped by rememberSaveable { mutableStateOf<String?>(null) }
    val statsNav = StatsNav(
        onBack = { nav.popBackStack() },
        onSeeAll = { nav.go("stats/top/$it") },
        onArtist = { nav.go("artist/$it") }, onAlbum = { nav.go("album/$it") },
        onGenre = { nav.go("genre/${encode(it)}") },
        onWrapped = { wrapped = it },
        onItem = { k, id -> nav.go("stats/item/$k/${encode(id)}") },
    )

    Box(Modifier.fillMaxSize()) {
    Column(Modifier.fillMaxSize().background(Background)) {
        Box(Modifier.weight(1f).statusBarsPadding()) {
            NavHost(
                nav, startDestination = Route.HOME, modifier = Modifier.fillMaxSize(),
                enterTransition = { pageEnter() },
                exitTransition = { pageExit() },
                popEnterTransition = { pagePopEnter() },
                popExitTransition = { pagePopExit() },
                predictivePopEnterTransition = { pagePopEnter() },
                predictivePopExitTransition = { pagePopExit() },
            ) {
                pageComposable(Route.HOME) {
                    HomeScreen(
                        onAlbum = { nav.go("album/$it") }, onSettings = { nav.go(Route.SETTINGS) },
                        onMix = { nav.go("mix/${encode(it)}") }, onAllMixes = { nav.go(Route.MIXES) },
                        onStats = { nav.go(Route.STATS) }, onWrapped = { wrapped = it },
                        onDiscover = { nav.go(Route.DISCOVER) }, onRequests = { nav.go(Route.REQUESTS) },
                    )
                }
                pageComposable(Route.STATS) { StatsScreen(statsNav) }
                pageComposable(Route.STATS_TOP, listOf(navArgument("kind") { type = NavType.StringType })) {
                    TopListScreen(it.arguments?.getString("kind").orEmpty(), statsNav)
                }
                pageComposable(Route.STATS_ITEM, listOf(navArgument("kind") { type = NavType.StringType }, navArgument("id") { type = NavType.StringType })) {
                    ItemStatsScreen(it.arguments?.getString("kind").orEmpty(), it.arguments?.getString("id").orEmpty(), statsNav)
                }
                pageComposable(Route.LIBRARY) {
                    LibraryScreen(
                        onArtist = { nav.go("artist/$it") }, onAlbum = { nav.go("album/$it") },
                        onGenre = { nav.go("genre/${encode(it)}") },
                    )
                }
                pageComposable(Route.RADIO) { RadioScreen() }
                pageComposable(Route.MIXES) { MixesScreen(onBack = { nav.popBackStack() }, onMix = { nav.go("mix/${encode(it)}") }) }
                pageComposable(Route.MIX, listOf(navArgument("id") { type = NavType.StringType })) {
                    MixScreen(it.arguments?.getString("id").orEmpty(), onBack = { nav.popBackStack() })
                }
                pageComposable(Route.GENRE, listOf(navArgument("name") { type = NavType.StringType })) {
                    GenreScreen(
                        it.arguments?.getString("name").orEmpty(), onBack = { nav.popBackStack() },
                        onAlbum = { id -> nav.go("album/$id") }, onArtist = { id -> nav.go("artist/$id") },
                        onMix = { id -> nav.go("mix/${encode(id)}") },
                    )
                }
                pageComposable(Route.SEARCH) {
                    SearchScreen(
                        onArtist = { nav.go("artist/$it") }, onAlbum = { nav.go("album/$it") }, focusRequest = searchFocus,
                        onRequestArtist = { nav.go("request-artist/${encode(it)}") }, onRequests = { nav.go(Route.REQUESTS) },
                    )
                }
                pageComposable(Route.PLAYLISTS) { PlaylistsScreen(onPlaylist = { nav.go("playlist/$it") }, onAiPlaylist = { nav.go("ai-playlist") }) }
                pageComposable(Route.DISCOVER) { dev.dickey.stereo.ui.discover.DiscoverScreen(onBack = { nav.popBackStack() }, onRequests = { nav.go(Route.REQUESTS) }) }
                pageComposable(Route.REQUESTS) { dev.dickey.stereo.ui.requests.RequestsScreen(onBack = { nav.popBackStack() }, onAlbum = { nav.go("album/$it") }) }
                pageComposable(Route.REQUEST_ARTIST, listOf(navArgument("mbid") { type = NavType.StringType })) {
                    dev.dickey.stereo.ui.requests.RequestArtistScreen(it.arguments?.getString("mbid").orEmpty(), onBack = { nav.popBackStack() })
                }
                pageComposable(Route.AI_PLAYLIST) {
                    dev.dickey.stereo.ui.aiplaylist.AiPlaylistScreen(
                        onBack = { nav.popBackStack() },
                        onSaved = { id -> nav.popBackStack(); nav.go("playlist/$id") },
                    )
                }
                pageComposable(Route.PLAYLIST, listOf(navArgument("id") { type = NavType.StringType })) {
                    PlaylistScreen(it.arguments?.getString("id").orEmpty(), onDeleted = { nav.popBackStack() })
                }
                pageComposable(Route.ARTIST, listOf(navArgument("id") { type = NavType.StringType })) {
                    ArtistScreen(it.arguments?.getString("id").orEmpty(), onAlbum = { id -> nav.go("album/$id") })
                }
                pageComposable(Route.ALBUM, listOf(navArgument("id") { type = NavType.StringType })) {
                    AlbumScreen(it.arguments?.getString("id").orEmpty(), onArtist = { id -> nav.go("artist/$id") })
                }
                pageComposable(Route.SETTINGS) { SettingsScreen(onBack = { nav.popBackStack() }) }
            }
        }
        UpdateBanner()
        ResumeBanner()
        AnimatedVisibility(
            player.hasMedia,
            enter = slideInVertically(tween(Motion.PAGE, easing = Motion.Enter)) { it },
            exit = slideOutVertically(tween(Motion.EXIT, easing = Motion.Exit)) { it },
        ) {
            MiniPlayer(player, onOpen = { nowPlaying = true })
        }
        TabBar(visibleTabs, currentTab) { tab ->
            if (tab == Route.SEARCH) searchFocus++
            if (tab == currentTab) {
                // Reselecting the tab you are on: nothing to animate. At its root it does nothing; deeper in that
                // tab's stack it pops back to the root.
                if (route != tab) nav.popBackStack(tab, inclusive = false)
            } else {
                currentTab = tab
                // Leave the tab you were in with its stack saved (scroll position, details opened on top) and bring
                // back the target tab's saved stack, if it has one.
                nav.popBackStack(Route.HOME, inclusive = false, saveState = true)
                if (tab != Route.HOME) nav.navigate(tab) { launchSingleTop = true; restoreState = true }
            }
        }
    }
    BackHandler(nowPlaying) { nowPlaying = false }
    AnimatedVisibility(
        nowPlaying,
        enter = slideInVertically(tween(Motion.PAGE, easing = Motion.Enter)) { it },
        exit = slideOutVertically(tween(Motion.EXIT, easing = Motion.Exit)) { it },
    ) {
        NowPlayingScreen(onClose = { nowPlaying = false }, onAlbum = { id -> nowPlaying = false; nav.go("album/$id") },
            onArtist = { id -> nowPlaying = false; nav.go("artist/$id") })
    }
    wrapped?.let { period -> WrappedScreen(period, onClose = { wrapped = null }) }
    }
}

@Composable
private fun TabBar(tabs: List<Tab>, currentTab: String, onTab: (String) -> Unit) {
    NavigationBar(containerColor = Background) {
        tabs.forEach { tab ->
            NavigationBarItem(
                selected = tab.route == currentTab,
                onClick = { onTab(tab.route) },
                icon = { Icon(tab.icon, contentDescription = null) },
                label = { Text(tab.label) },
                colors = NavigationBarItemDefaults.colors(
                    selectedIconColor = AccentText, selectedTextColor = AccentText,
                    unselectedIconColor = TextSecondary, unselectedTextColor = TextSecondary,
                    indicatorColor = Color.Transparent,
                ),
            )
        }
    }
}

@Composable
private fun MiniPlayer(p: PlayerState, onOpen: () -> Unit) {
    val playback = LocalContainer.current.playback
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp)
            .clip(RoundedCornerShape(MiniPlayerRadius)).background(Raised).clickable(onClick = onOpen),
    ) {
        Row(Modifier.swipeToSkip(onNext = playback::next, onPrevious = playback::previous).padding(start = 8.dp, top = 8.dp, bottom = 8.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            CoverImage(p.coverArt, Modifier.size(44.dp), sizePx = 150, radius = 6.dp)
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(p.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
                Text(p.artist, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, fontSize = 13.sp, color = TextSecondary)
            }
            StereoIconButton(
                if (p.playing) StereoIcons.Pause else StereoIcons.Play,
                if (p.playing) "Pause" else "Play",
                playback::togglePlayPause,
            )
        }
        // thin progress line
        Box(Modifier.fillMaxWidth().height(2.dp).background(Track)) {
            Box(Modifier.fillMaxWidth(TimeFormat.progress(p.positionMs, p.durationMs)).height(2.dp).background(AccentText))
        }
    }
}

/** "Continue from Stereo Desktop: Song · 2:14": another device's queue, loaded paused only when tapped. */
@Composable
private fun ResumeBanner() {
    val playback = LocalContainer.current.playback
    val offer by playback.resumeOffer.collectAsState()
    val o = offer ?: return
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp).clip(RoundedCornerShape(MiniPlayerRadius)).background(Raised)
            .padding(start = 16.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            "Continue from ${o.from}: ${o.title} · ${TimeFormat.clock(o.positionMs)}",
            Modifier.weight(1f).padding(vertical = 10.dp), maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall,
        )
        TextButton(onClick = playback::resumeOffered) { Text("Resume", color = AccentText) }
        TextButton(onClick = playback::dismissOffer) { Text("Dismiss", color = TextSecondary) }
    }
}

@Composable
private fun UpdateBanner() {
    val updates = LocalContainer.current.updates
    val state by updates.state.collectAsState()
    val text: String
    val action: String?
    when (val s = state) {
        is UpdateState.Available -> { text = "Update to ${s.info.version}"; action = "Install" }
        is UpdateState.Downloading -> { text = "Downloading ${s.info.version}… ${if (s.total > 0) (s.done * 100 / s.total).toInt() else 0}%"; action = null }
        is UpdateState.NeedsInstallPermission -> { text = "Allow Stereo to install updates"; action = "Allow" }
        is UpdateState.Installing -> { text = "Installing ${s.info.version}…"; action = null }
        is UpdateState.AwaitingConfirmation -> { text = "Confirm the install of ${s.info.version}"; action = "Install now" }
        else -> return
    }
    Row(
        Modifier.fillMaxWidth().background(Raised).padding(start = 16.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("$text", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        if (action != null) {
            TextButton(onClick = updates::onTap) { Text(action, color = AccentText) }
            if (state is UpdateState.AwaitingConfirmation) TextButton(onClick = updates::cancelInstall) { Text("Cancel", color = TextSecondary) }
            else TextButton(onClick = updates::dismiss) { Text("Later", color = TextSecondary) }
        }
    }
}

/** Opening a detail screen that is already on top (the same album from its own page, say) does not push it again. */
private fun androidx.navigation.NavController.go(route: String) = navigate(route) { launchSingleTop = true }
