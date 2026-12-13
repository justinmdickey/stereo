package dev.dickey.stereo.ui.discover

import dev.dickey.stereo.ui.theme.Track
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import dev.dickey.stereo.ui.components.Shelf
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import coil3.compose.SubcomposeAsyncImage
import coil3.compose.SubcomposeAsyncImageContent
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.radio.Discover
import dev.dickey.stereo.radio.DiscoverItem
import dev.dickey.stereo.radio.RadioApi
import dev.dickey.stereo.radio.RequestState
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary

/** Discover page (route `discover`): shelves of suggestion cards. Contract in docs/design.md. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DiscoverScreen(onBack: () -> Unit, onRequests: () -> Unit = {}) {
    val container = LocalContainer.current
    val api = container.radioApi
    val vm = viewModel<DiscoverViewModel>(key = "discover:${container.accountKey()}")
    val context = LocalContext.current
    LaunchedEffect(Unit) { if (vm.shelves == null && !vm.loading) vm.load(api) }
    LaunchedEffect(vm.toast) {
        vm.toast?.let { Toast.makeText(context, it, Toast.LENGTH_SHORT).show(); vm.toast = null }
    }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            StereoIconButton(StereoIcons.Back, "Back", onBack)
            Text("Discover", style = MaterialTheme.typography.headlineMedium, modifier = Modifier.padding(start = 4.dp).weight(1f))
            if (vm.canRequest) TextButton(onClick = onRequests, modifier = Modifier.semantics { contentDescription = "Open Requests" }) { Text("Requests", color = AccentText) }
            StereoIconButton(StereoIcons.Refresh, "Refresh", { vm.load(api, refresh = true) })
        }
        val shelves = vm.shelves
        when {
            shelves == null && vm.loading -> Row(Modifier.fillMaxWidth().padding(20.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(color = AccentText, modifier = Modifier.size(24.dp), strokeWidth = 2.dp)
                Text("Finding music...", color = TextSecondary, modifier = Modifier.padding(start = 12.dp))
            }
            shelves == null -> RetryBlock(vm.error) { vm.load(api) }
            else -> PullToRefreshBox(isRefreshing = vm.loading && vm.rerolling, onRefresh = { vm.load(api, refresh = true) }, modifier = Modifier.fillMaxSize()) {
              LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
                if (vm.loading) item {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(color = AccentText, modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                        Text(if (vm.rerolling) Discover.REFRESHING else "Finding music...", color = TextSecondary, fontSize = 13.sp, modifier = Modifier.padding(start = 10.dp))
                    }
                }
                if (vm.error && !vm.loading) item {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(Discover.LOAD_ERROR, color = MaterialTheme.colorScheme.error, fontSize = 13.sp, modifier = Modifier.weight(1f))
                        TextButton(onClick = { vm.load(api) }) { Text("Retry", color = AccentText) }
                    }
                }
                if (shelves.isEmpty() && !vm.error) item {
                    Text("Nothing to suggest yet. Play some more music and check back.", color = TextSecondary, modifier = Modifier.padding(20.dp))
                }
                items(shelves, key = { it.id }) { shelf ->
                    Shelf(shelf.title, shelf.items, key = "discover:${shelf.id}", subtitle = shelf.subtitle, rows = 2) { item ->
                        val state = when {
                            item.key in vm.requesting -> RequestState.REQUESTING
                            else -> Discover.initialState(item)
                        }
                        DiscoverTile(item, state, vm.canRequest, onRequest = { vm.request(api, item) }, onListen = { openLink(context, item.listenUrl) },
                            onHide = { vm.hide(api, item) })
                    }
                }
                // Undo for Not interested.
                item(key = "hidden-link") {
                    TextButton(
                        onClick = { vm.loadHidden(api) },
                        modifier = Modifier.padding(start = 8.dp, top = 12.dp).semantics { contentDescription = "Hidden suggestions" },
                    ) { Text(if (vm.hiddenCount > 0) "Hidden suggestions (${vm.hiddenCount})" else "Hidden suggestions", color = TextSecondary) }
                }
              }
            }
        }
    }
    vm.hidden?.let { list ->
        AlertDialog(
            onDismissRequest = { vm.hidden = null },
            containerColor = Raised,
            title = { Text("Hidden suggestions") },
            text = {
                if (list.isEmpty()) Text("Nothing is hidden.", color = TextSecondary)
                else LazyColumn {
                    items(list, key = { it.key }) { h ->
                        Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(h.name, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                Text(h.line, style = MaterialTheme.typography.bodySmall, color = TextSecondary)
                            }
                            TextButton(onClick = { vm.unhide(api, h) }, modifier = Modifier.semantics { contentDescription = "Show ${h.name} again" }) {
                                Text("Show again", color = AccentText)
                            }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { vm.hidden = null }) { Text("Close", color = AccentText) } },
        )
    }
}

@Composable
private fun RetryBlock(failed: Boolean, onRetry: () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(20.dp), horizontalAlignment = Alignment.Start) {
        Text(if (failed) Discover.LOAD_ERROR else "Finding music...", color = if (failed) MaterialTheme.colorScheme.error else TextSecondary)
        if (failed) TextButton(onClick = onRetry) { Text("Retry", color = AccentText) }
    }
}

private fun openLink(context: android.content.Context, url: String?) {
    if (url.isNullOrBlank()) return
    try {
        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } catch (_: ActivityNotFoundException) {
        Toast.makeText(context, "No browser to open that", Toast.LENGTH_SHORT).show()
    }
}

/**
 * One tile in the Library's cell size. Tap = Listen (when there is a link); the Request icon sits on the cover's corner
 * (plus becomes a check once requested); long-press opens a menu with both. Under the title only what differs per tile:
 * "Artist · year" for albums, the artist for songs. The shelf's reason is in the header.
 */
@Composable
private fun DiscoverTile(item: DiscoverItem, state: RequestState, canRequest: Boolean, onRequest: () -> Unit, onListen: () -> Unit, onHide: () -> Unit) {
    val showRequest = Discover.showRequest(item, canRequest)
    val hasLink = !item.listenUrl.isNullOrBlank()
    var menu by remember { mutableStateOf(false) }
    val requested = state == RequestState.REQUESTED
    val busy = state == RequestState.REQUESTING
    val sub = item.subtitle ?: item.artist?.takeIf { item.kind == "song" && it.isNotBlank() }
    Box {
        Column(
            Modifier.fillMaxWidth().combinedClickable(
                enabled = true,
                onClickLabel = if (hasLink) "Listen to ${item.name}" else null,
                onClick = { if (hasLink) onListen() else menu = true },
                onLongClickLabel = "More options",
                onLongClick = { menu = true },
            ).padding(bottom = 4.dp),
        ) {
            DiscoverCover(item)
            Text(item.name, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(top = 6.dp))
            if (sub != null) Text(sub, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = TextSecondary)
            item.because?.let { Text(it, maxLines = 2, overflow = TextOverflow.Ellipsis, fontSize = 11.sp, lineHeight = 14.sp, color = TextMuted) }
        }
        if (showRequest) Box(
            Modifier.align(Alignment.TopEnd).padding(6.dp).size(44.dp).clickable(
                enabled = state == RequestState.IDLE,
                onClickLabel = "Request ${item.name}", role = androidx.compose.ui.semantics.Role.Button, onClick = onRequest,
            ),
            contentAlignment = Alignment.Center,
        ) {
            Box(
                Modifier.size(32.dp).clip(CircleShape).background(if (requested) Accent else Raised).border(1.dp, Track, CircleShape)
                    .semantics { contentDescription = if (requested) "Requested" else if (busy) "Requesting" else "Request ${item.name}" },
                contentAlignment = Alignment.Center,
            ) {
                when {
                    busy -> CircularProgressIndicator(color = AccentText, modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                    requested -> Icon(StereoIcons.Check, contentDescription = null, tint = OnAccent, modifier = Modifier.size(18.dp))
                    else -> Icon(StereoIcons.Plus, contentDescription = null, tint = TextPrimary, modifier = Modifier.size(18.dp))
                }
            }
        }
        DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = Raised) {
            if (hasLink) DropdownMenuItem(text = { Text("Listen") }, onClick = { menu = false; onListen() })
            if (showRequest) DropdownMenuItem(
                text = { Text(if (requested) "Requested" else if (busy) "Requesting..." else "Request") },
                enabled = state == RequestState.IDLE, onClick = { menu = false; onRequest() },
            )
            if (item.kind != "song") DropdownMenuItem(text = { Text(Discover.NOT_INTERESTED) }, onClick = { menu = false; onHide() })
        }
    }
}

/**
 * Cover square: album art, or a tinted letter on a name-derived colour (also when the image fails): a circle for an
 * artist, a rounded square for an album, so a missing image looks chosen.
 */
@Composable
private fun DiscoverCover(item: DiscoverItem) {
    val box = Modifier.fillMaxWidth().aspectRatio(1f)
    // An album shows its cover; an artist its photo (round) when the server found one, else the letter circle.
    val url = if (item.kind == "album") item.coverUrl else if (item.kind == "artist") item.imageUrl else null
    if (url.isNullOrBlank()) {
        LetterPlaceholder(item, box)
        return
    }
    Box(box.clip(if (item.kind == "artist") CircleShape else RoundedCornerShape(8.dp)).background(Raised)) {
        SubcomposeAsyncImage(
            model = url, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize(),
            error = { LetterPlaceholder(item, Modifier.fillMaxSize()) },
            success = { SubcomposeAsyncImageContent() },
        )
    }
}

@Composable
private fun LetterPlaceholder(item: DiscoverItem, modifier: Modifier) {
    val letter = item.name.trim().firstOrNull { it.isLetterOrDigit() }?.uppercaseChar()?.toString() ?: "?"
    BoxWithConstraints(modifier.clip(if (item.kind == "artist") CircleShape else RoundedCornerShape(8.dp)).background(tintFor(item.name)), contentAlignment = Alignment.Center) {
        Text(letter, fontSize = (maxWidth.value * 0.4f).sp, fontWeight = FontWeight.Bold, color = TextPrimary, textAlign = TextAlign.Center)
    }
}

/** A dark tint from the name's hash, so the same artist always gets the same colour. */
internal fun tintFor(name: String): Color {
    val hue = ((name.hashCode() and 0x7fffffff) % 360).toFloat()
    // A deep tint under a light letter in dark; a pale tint under a dark letter in light.
    return if (dev.dickey.stereo.ui.theme.ThemeState.isDark) Color.hsv(hue, 0.45f, 0.45f) else Color.hsv(hue, 0.30f, 0.92f)
}
