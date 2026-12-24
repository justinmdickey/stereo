package dev.dickey.stereo.ui.home

import dev.dickey.stereo.ui.theme.Hairline
import dev.dickey.stereo.ui.theme.Surface
import androidx.compose.foundation.border
import dev.dickey.stereo.ui.components.GroupMargin
import dev.dickey.stereo.ui.components.group
import androidx.compose.foundation.shape.CircleShape
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.update.offered
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.foundation.background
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.api.Album
import dev.dickey.stereo.data.LoadViewModel
import dev.dickey.stereo.data.MixInfo
import dev.dickey.stereo.ui.components.AlbumTile
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.LoadView
import dev.dickey.stereo.ui.components.Shelf
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.mixes.MixTile
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import java.util.Calendar

data class HomeData(val recent: List<Album>, val newest: List<Album>, val mixes: List<MixInfo>)

fun greeting(hourOfDay: Int): String = when (hourOfDay) {
    in 5..11 -> "Good morning"
    in 12..17 -> "Good afternoon"
    else -> "Good evening"
}

/** Home: the Discover page. Greeting, jump back in, mixes made for you, recently added. */
@Composable
fun HomeScreen(onAlbum: (String) -> Unit, onSettings: () -> Unit, onMix: (String) -> Unit, onAllMixes: () -> Unit, onStats: () -> Unit = {}, onWrapped: (String) -> Unit = {}, onDiscover: () -> Unit = {}, onRequests: () -> Unit = {}) {
    val container = LocalContainer.current
    val vm = viewModel<LoadViewModel<HomeData>>(key = "home:${container.accountKey()}") {
        LoadViewModel {
            val api = container.requireClient()
            coroutineScope {
                val recent = async { api.getAlbumList2("recent", 8).album }
                val newest = async { api.getAlbumList2("newest", 20).album }
                // Mixes are a bonus: if their lookup fails Home still shows the rest.
                val mixes = async {
                    try { container.mixes.catalog() } catch (e: CancellationException) { throw e } catch (e: Exception) { emptyList() }
                }
                HomeData(recent.await(), newest.await(), mixes.await())
            }
        }
    }
    val state by vm.state.collectAsState()
    // Requests row: how many requests are still active; null (row hidden) when the server has no Lidarr or can't be reached.
    var requestsActive by remember { mutableStateOf<Int?>(null) }
    // Discover and Requests need the optional radio server.
    val radioConfigured by container.radioPrefs.configured.collectAsState(initial = false)
    LaunchedEffect(radioConfigured) {
        if (!radioConfigured) { requestsActive = null; return@LaunchedEffect }
        requestsActive = try { dev.dickey.stereo.radio.Requests.activeCount(container.radioApi.requests().items) }
        catch (e: CancellationException) { throw e } catch (_: Exception) { null }
    }
    // "Jump back in" follows what you play: refresh each time Home is shown again (first show already loaded).
    var shown by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(Unit) { if (shown) vm.refresh() else shown = true }

    val update by container.updates.state.collectAsState()
    LoadView(state, onRetry = vm::reload) { data ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
            item {
                Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp, top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(greeting(Calendar.getInstance().get(Calendar.HOUR_OF_DAY)), fontSize = 13.sp, color = TextMuted)
                        dev.dickey.stereo.ui.components.Wordmark(Modifier.padding(top = 2.dp).height(27.dp))
                    }
                    StereoIconButton(StereoIcons.BarChart, "Stats", onStats)
                    SettingsButton(update.offered != null, onSettings)
                }
            }
            item { dev.dickey.stereo.ui.stats.HomeStatsCard(onOpen = onStats, onWrapped = onWrapped) }
            if (data.recent.isNotEmpty()) {
                item { Text("Jump back in", style = MaterialTheme.typography.titleMedium, color = TextPrimary, modifier = Modifier.padding(start = 16.dp, top = 24.dp, bottom = 8.dp)) }
                items(data.recent.take(4).chunked(2)) { pair ->
                    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        pair.forEach { JumpBackTile(it, { onAlbum(it.id) }, Modifier.weight(1f)) }
                        if (pair.size == 1) Box(Modifier.weight(1f)) {}
                    }
                }
            }
            if (data.mixes.isNotEmpty()) {
                item {
                    Shelf("Made for you", data.mixes.filter { it.number != null }.take(3) + data.mixes.filter { it.number == null }.take(3), action = "All mixes", onAction = onAllMixes) { MixTile(it, onClick = { onMix(it.id) }) }
                }
            }
            if (radioConfigured) item { DiscoverRow(onDiscover) }
            requestsActive?.let { n -> item { RequestsRow(n, onRequests) } }
            if (data.newest.isNotEmpty()) {
                item {
                    Shelf("Recently added", data.newest) { AlbumTile(it, onClick = { onAlbum(it.id) }, titleLines = 2) }
                }
            }
            if (data.recent.isEmpty() && data.newest.isEmpty() && data.mixes.isEmpty()) {
                item { Text("Nothing here yet. Play something from the Library or Search.", Modifier.padding(20.dp), color = TextSecondary) }
            }
        }
    }
}

/** The gear; with [update] a dot in the accent colour, which TalkBack reads as "Settings, update available". */
@Composable
internal fun SettingsButton(update: Boolean, onClick: () -> Unit) {
    Box {
        StereoIconButton(StereoIcons.Settings, if (update) "Settings, update available" else "Settings", onClick)
        // On the gear's top right corner, with a ring of the page around it.
        if (update) Box(Modifier.align(Alignment.TopEnd).padding(top = 9.dp, end = 9.dp).size(12.dp).clip(CircleShape).background(Background).padding(2.dp).clip(CircleShape).background(AccentText))
    }
}

/** One cell of the 2x2 "jump back in" grid: a 52 dp row, cover then title. */
@Composable
private fun JumpBackTile(album: Album, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Row(
        modifier.height(52.dp).clip(RoundedCornerShape(6.dp)).background(Surface).border(1.dp, Hairline, RoundedCornerShape(6.dp)).clickable(onClickLabel = "Open ${album.name}", onClick = onClick),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CoverImage(album.artId, Modifier.size(52.dp), sizePx = 150, radius = 0.dp)
        Text(
            album.name, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis,
            color = TextPrimary, modifier = Modifier.padding(horizontal = 10.dp),
        )
    }
}

/** Entry to the Discover page, right after "Made for you". */
@Composable
private fun DiscoverRow(onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(start = GroupMargin, end = GroupMargin, top = 24.dp).group()
            .clickable(onClickLabel = "Open Discover", onClick = onClick).padding(horizontal = 16.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text("Discover", fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = TextPrimary)
            Text("New artists and albums, picked from what you play", fontSize = 12.sp, color = TextMuted, modifier = Modifier.padding(top = 2.dp))
        }
        androidx.compose.material3.Icon(StereoIcons.ChevronRight, contentDescription = null, tint = TextMuted, modifier = Modifier.padding(start = 8.dp).size(20.dp))
    }
}

/** Entry to the Requests page, after Discover; the trailing text counts what is still active. Only shown when the server has Lidarr. */
@Composable
private fun RequestsRow(active: Int, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(start = GroupMargin, end = GroupMargin, top = 12.dp).group()
            .clickable(onClickLabel = "Open Requests", onClick = onClick).padding(horizontal = 16.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text("Requests", fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = TextPrimary)
            Text(dev.dickey.stereo.radio.Requests.HOME_SUBTITLE, fontSize = 12.sp, color = TextMuted, modifier = Modifier.padding(top = 2.dp))
        }
        if (active > 0) Text("$active active", fontSize = 13.sp, color = TextSecondary)
        androidx.compose.material3.Icon(StereoIcons.ChevronRight, contentDescription = null, tint = TextMuted, modifier = Modifier.padding(start = 8.dp).size(20.dp))
    }
}
