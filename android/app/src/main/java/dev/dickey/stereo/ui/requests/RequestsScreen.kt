package dev.dickey.stereo.ui.requests

import dev.dickey.stereo.ui.components.LineButton
import dev.dickey.stereo.ui.components.Chevron
import dev.dickey.stereo.ui.components.groupRow
import androidx.compose.foundation.lazy.itemsIndexed
import android.widget.Toast
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.radio.ReqItem
import dev.dickey.stereo.radio.ReqTab
import dev.dickey.stereo.radio.Requests
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.delay

/** The Requests page (route `requests`): what you asked for, and where it is. Contract in docs/design.md. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RequestsScreen(onBack: () -> Unit, onAlbum: (String) -> Unit) {
    val container = LocalContainer.current
    val api = container.radioApi
    val vm = viewModel<RequestsViewModel>(key = "requests:${container.accountKey()}")
    val context = LocalContext.current
    LaunchedEffect(Unit) { vm.load(api) }
    LaunchedEffect(vm.toast) { vm.toast?.let { Toast.makeText(context, it, Toast.LENGTH_SHORT).show(); vm.toast = null } }
    // Every 10 s while the screen is open and anything is still active.
    val auto = vm.items?.let(Requests::shouldAutoRefresh) == true
    LaunchedEffect(auto) {
        while (auto) { delay(Requests.REFRESH_MS); vm.load(api, refresh = true, silent = true) }
    }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            StereoIconButton(StereoIcons.Back, "Back", onBack)
            Text("Requests", style = MaterialTheme.typography.headlineMedium, modifier = Modifier.padding(start = 4.dp).weight(1f))
            StereoIconButton(StereoIcons.Refresh, "Refresh", { vm.load(api, refresh = true) })
        }
        val items = vm.items
        when {
            vm.unavailable -> Text("Lidarr isn't set up on the server", color = TextSecondary, modifier = Modifier.padding(20.dp))
            items == null && vm.loading -> Row(Modifier.fillMaxWidth().padding(20.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(color = AccentText, modifier = Modifier.height(24.dp), strokeWidth = 2.dp)
                Text("Loading...", color = TextSecondary, modifier = Modifier.padding(start = 12.dp))
            }
            items == null -> Column(Modifier.padding(20.dp)) {
                Text(Requests.LOAD_ERROR, color = MaterialTheme.colorScheme.error)
                LineButton("Retry", { vm.load(api) })
            }
            else -> {
                val tab = vm.tab ?: Requests.defaultTab(items)
                val counts = Requests.counts(items)
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    ReqTab.entries.forEach { t ->
                        FilterChip(
                            selected = t == tab, onClick = { vm.tab = t },
                            label = { Text(if ((counts[t] ?: 0) > 0) "${t.label} ${counts[t]}" else t.label) },
                            colors = FilterChipDefaults.filterChipColors(selectedContainerColor = Accent, selectedLabelColor = OnAccent),
                        )
                    }
                }
                vm.message?.let {
                    Text(it, color = TextMuted, fontSize = 13.sp, modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp))
                }
                PullToRefreshBox(isRefreshing = vm.refreshing, onRefresh = { vm.load(api, refresh = true) }, modifier = Modifier.fillMaxSize()) {
                    val shown = Requests.filter(items, tab)
                    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
                        if (items.isEmpty()) item { Text(Requests.EMPTY, color = TextSecondary, modifier = Modifier.padding(20.dp)) }
                        else if (shown.isEmpty()) item { Text("Nothing here.", color = TextSecondary, modifier = Modifier.padding(20.dp)) }
                        itemsIndexed(shown, key = { _, it -> it.id }) { i, item ->
                            Box(Modifier.groupRow(i, shown.size)) { RequestRow(
                                item, busy = item.id in vm.busy,
                                onOpen = { item.openAlbumId?.let(onAlbum) },
                                onRetry = { vm.retry(api, item) },
                                onRemove = { vm.dismiss(api, item) },
                            ) }
                        }
                        item { Text(Requests.FOOTER, color = TextMuted, fontSize = 12.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 16.dp)) }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun RequestRow(item: ReqItem, busy: Boolean, onOpen: () -> Unit, onRetry: () -> Unit, onRemove: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val openable = item.status == "ready" && item.openAlbumId != null
    Box {
        Row(
            Modifier.fillMaxWidth().combinedClickable(
                onClickLabel = if (openable) "Open ${item.name}" else null,
                onClick = { if (openable) onOpen() },
                onLongClickLabel = "Remove from list", onLongClick = { menu = true },
            ).padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ReqCover(item.coverUrl, item.name, 52.dp, round = false)
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(item.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Requests.rowSubtitle(item)?.let { Text(it, color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                Pill(item.statusText.ifBlank { item.status }, pillTone(item.status), Modifier.padding(top = 4.dp))
                Requests.progressFraction(item)?.let {
                    LinearProgressIndicator(progress = { it }, color = AccentText, trackColor = Raised, modifier = Modifier.padding(top = 6.dp).fillMaxWidth().height(3.dp).clip(RoundedCornerShape(2.dp)))
                }
            }
            if (openable) Chevron()
            if (item.canRetry) OutlinedButton(onClick = onRetry, enabled = !busy, modifier = Modifier.semantics { contentDescription = "Retry ${item.name}" }) {
                Text("Retry", color = AccentText)
            }
        }
        DropdownMenu(menu, onDismissRequest = { menu = false }, containerColor = Raised) {
            DropdownMenuItem(text = { Text("Remove from list") }, onClick = { menu = false; onRemove() })
        }
    }
}
