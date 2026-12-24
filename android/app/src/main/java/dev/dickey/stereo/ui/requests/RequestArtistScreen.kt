package dev.dickey.stereo.ui.requests

import dev.dickey.stereo.ui.components.LineButton
import dev.dickey.stereo.ui.components.groupRow
import androidx.compose.foundation.lazy.itemsIndexed
import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.radio.ReqAlbum
import dev.dickey.stereo.radio.ReqChoice
import dev.dickey.stereo.radio.ReqMonitor
import dev.dickey.stereo.radio.Requests
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextSecondary

/** Preview of an artist that is not in the library yet (route `request-artist/{mbid}`): overview, discography, Add artist. */
@Composable
fun RequestArtistScreen(mbid: String, onBack: () -> Unit) {
    val container = LocalContainer.current
    val api = container.radioApi
    val vm = viewModel<RequestArtistViewModel>(key = "request-artist:$mbid:${container.accountKey()}")
    val context = LocalContext.current
    val sessionRequested by container.requestedMbids.collectAsState()
    LaunchedEffect(mbid) { if (vm.page == null) vm.load(api, mbid) }
    LaunchedEffect(vm.toast) { vm.toast?.let { Toast.makeText(context, it, Toast.LENGTH_SHORT).show(); vm.toast = null } }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 8.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            StereoIconButton(StereoIcons.Back, "Back", onBack)
        }
        val page = vm.page
        when {
            page == null && vm.loading -> CircularProgressIndicator(color = AccentText, modifier = Modifier.padding(24.dp).size(28.dp), strokeWidth = 2.dp)
            page == null -> Column(Modifier.padding(20.dp)) {
                Text("Couldn't load this artist", color = MaterialTheme.colorScheme.error)
                LineButton("Retry", { vm.load(api, mbid) })
            }
            else -> {
                fun stateOf(a: ReqAlbum) = if (a.state == "none" && (a.mbid in vm.requestedAlbums || a.mbid in sessionRequested)) "requested" else a.state
                val artistState = if (page.state == "none" && (vm.artistRequested || page.mbid in sessionRequested)) "requested" else page.state
                LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
                    item {
                        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                            ReqCover(page.imageUrl, page.name, 112.dp, round = true)
                            Text(page.name, style = MaterialTheme.typography.headlineSmall, modifier = Modifier.padding(top = 12.dp))
                            val sub = listOfNotNull(page.hint?.takeIf { it.isNotBlank() }, page.type?.takeIf { it.isNotBlank() && page.hint.isNullOrBlank() }).joinToString(" · ")
                            if (sub.isNotEmpty()) Text(sub, color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                        }
                        Overview(page.overview)
                        page.message?.takeIf { it.isNotBlank() }?.let { Text(it, color = TextMuted, fontSize = 13.sp, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) }
                        Box(Modifier.fillMaxWidth().padding(16.dp)) {
                            when (val p = Requests.pill(artistState)) {
                                null -> Button(
                                    onClick = { vm.openSheet(api, null) }, modifier = Modifier.fillMaxWidth(),
                                    colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = OnAccent),
                                ) { Text("Add artist") }
                                else -> Pill(p, if (p == "Requested") PillTone.ACCENT else PillTone.READY, Modifier.align(Alignment.Center))
                            }
                        }
                    }
                    for ((title, albums) in Requests.sections(page.albums)) {
                        item(key = "h-$title") { Text(title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(start = 16.dp, top = 12.dp, bottom = 4.dp)) }
                        itemsIndexed(albums, key = { _, it -> "$title-${it.mbid}" }) { i, a ->
                            val st = stateOf(a)
                            Row(Modifier.groupRow(i, albums.size).fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                                ReqCover(a.coverUrl, a.title, 48.dp)
                                Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                                    Text(a.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    a.year?.let { Text(it.toString(), color = TextSecondary, style = MaterialTheme.typography.bodySmall) }
                                }
                                val pill = Requests.pill(st)
                                if (pill != null) Pill(pill, if (st == "requested") PillTone.ACCENT else PillTone.READY)
                                else IconButton(onClick = { vm.openSheet(api, a) }, modifier = Modifier.semantics { contentDescription = "Request ${a.title}" }) {
                                    Icon(StereoIcons.Plus, contentDescription = null, tint = AccentText)
                                }
                            }
                        }
                    }
                }
                if (vm.sheetOpen) AddSheet(
                    artist = page.name, from = vm.sheetAlbum,
                    albums = Requests.pickable(page.albums.map { it.copy(state = stateOf(it)) }),
                    options = vm.options, busy = vm.adding, onDismiss = vm::closeSheet,
                    onAdd = { monitor, picked, choice ->
                        vm.add(api, monitor, picked, choice) { marked -> container.requestedMbids.value = container.requestedMbids.value + marked }
                    },
                )
            }
        }
    }
}

/** Four lines, "More" to expand. */
@Composable
private fun Overview(text: String?) {
    if (text.isNullOrBlank()) return
    var open by remember { mutableStateOf(false) }
    Text(
        text, color = TextSecondary, style = MaterialTheme.typography.bodyMedium,
        maxLines = if (open) Int.MAX_VALUE else 4, overflow = TextOverflow.Ellipsis,
        modifier = Modifier.fillMaxWidth().clickable(onClickLabel = if (open) "Show less" else "Show more") { open = !open }.padding(horizontal = 16.dp, vertical = 12.dp),
    )
}

/** "Add <artist>": What should Stereo get? Four choices, a pick list, and collapsed More options. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddSheet(
    artist: String, from: ReqAlbum?, albums: List<ReqAlbum>, options: dev.dickey.stereo.radio.ReqOptions?, busy: Boolean,
    onDismiss: () -> Unit, onAdd: (ReqMonitor, List<ReqAlbum>, ReqChoice) -> Unit,
) {
    var monitor by remember { mutableStateOf(Requests.monitorDefault(from != null)) }
    var picked by remember { mutableStateOf(setOf<String>()) }
    var more by remember { mutableStateOf(false) }
    var folder by remember { mutableStateOf<String?>(null) }
    var quality by remember { mutableStateOf<Int?>(null) }
    var meta by remember { mutableStateOf<Int?>(null) }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Raised) {
        Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding().padding(horizontal = 20.dp).padding(bottom = 16.dp)) {
            Text("Add $artist", style = MaterialTheme.typography.titleLarge)
            Text("What should Stereo get?", color = TextSecondary, modifier = Modifier.padding(top = 4.dp, bottom = 8.dp))
            Requests.monitorOptions(from != null).forEach { m ->
                Row(Modifier.fillMaxWidth().clickable { monitor = m }.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    RadioButton(selected = monitor == m, onClick = null, colors = RadioButtonDefaults.colors(selectedColor = AccentText))
                    Column(Modifier.padding(start = 12.dp)) {
                        Text(m.title)
                        Text(Requests.monitorSubtitle(m, from?.title), color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
            if (monitor == ReqMonitor.PICK) {
                if (albums.isEmpty()) Text("Nothing left to pick.", color = TextSecondary, modifier = Modifier.padding(vertical = 8.dp))
                albums.forEach { a ->
                    Row(Modifier.fillMaxWidth().clickable { picked = if (a.mbid in picked) picked - a.mbid else picked + a.mbid }, verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(checked = a.mbid in picked, onCheckedChange = null, colors = CheckboxDefaults.colors(checkedColor = Accent, checkmarkColor = OnAccent))
                        Text(listOfNotNull(a.title, a.year?.toString()).joinToString(" · "), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(start = 12.dp, top = 10.dp, bottom = 10.dp))
                    }
                }
            }
            Row(Modifier.fillMaxWidth().clickable { more = !more }.padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("More options", modifier = Modifier.weight(1f))
                Icon(if (more) StereoIcons.Close else StereoIcons.ChevronRight, contentDescription = null, tint = TextMuted, modifier = Modifier.size(18.dp))
            }
            if (!more) Text("Quality and folder: using your Lidarr defaults", color = TextMuted, style = MaterialTheme.typography.bodySmall)
            else if (options == null) Text("Quality and folder: using your Lidarr defaults", color = TextMuted, style = MaterialTheme.typography.bodySmall)
            else {
                val d = options.defaults
                Picker("Folder", options.rootFolders.map { it.path to it.path }, folder ?: d.rootFolderPath) { folder = it }
                Picker("Quality", options.qualityProfiles.map { it.id to it.name }, quality ?: d.qualityProfileId) { quality = it }
                Picker("Metadata", options.metadataProfiles.map { it.id to it.name }, meta ?: d.metadataProfileId) { meta = it }
            }
            Button(
                onClick = {
                    val chosen = if (monitor == ReqMonitor.ALBUM) listOfNotNull(from) else albums.filter { it.mbid in picked }
                    onAdd(monitor, chosen, ReqChoice(folder, quality, meta))
                },
                enabled = !busy && Requests.canAdd(monitor, picked.size),
                modifier = Modifier.fillMaxWidth().padding(top = 16.dp),
                colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = OnAccent),
            ) {
                if (busy) CircularProgressIndicator(color = OnAccent, modifier = Modifier.size(18.dp), strokeWidth = 2.dp) else Text(Requests.addButton(monitor))
            }
        }
    }
}

/** A labelled dropdown; [selected] is the current value (the Lidarr default until changed). */
@Composable
private fun <T> Picker(label: String, choices: List<Pair<T, String>>, selected: T?, onPick: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        Row(Modifier.fillMaxWidth().clickable { open = true }.padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(label, Modifier.weight(1f))
            Text(choices.firstOrNull { it.first == selected }?.second ?: "Default", color = TextSecondary, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(start = 12.dp))
        }
        DropdownMenu(open, onDismissRequest = { open = false }, containerColor = Raised) {
            choices.forEach { (v, name) -> DropdownMenuItem(text = { Text(name) }, onClick = { open = false; onPick(v) }) }
        }
    }
}
