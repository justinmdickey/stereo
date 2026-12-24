package dev.dickey.stereo.ui.aiplaylist

import dev.dickey.stereo.ui.components.groupRow
import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import dev.dickey.stereo.ui.components.StereoSwitch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import dev.dickey.stereo.ui.components.QuietButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.ui.components.SongThumb
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

private val EXAMPLES = listOf(
    "Upbeat 2000s indie for a road trip",
    "Rainy Sunday morning, quiet and warm",
    "Songs to get through a long workout",
    "Late night drive, moody and slow",
)

/** The prompt screen, then the draft screen. [onSaved] gets the new playlist's id. */
@Composable
fun AiPlaylistScreen(onBack: () -> Unit, onSaved: (String) -> Unit) {
    val vm = viewModel<AiPlaylistViewModel>()
    if (vm.songs == null) PromptScreen(vm, onBack) else DraftScreen(vm, onSaved)
}

@Composable
private fun PromptScreen(vm: AiPlaylistViewModel, onBack: () -> Unit) {
    val container = LocalContainer.current
    val playing by container.playback.state.collectAsState()
    val playingId = playing.mediaId?.takeIf { !it.startsWith("dj:") }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
        Row(Modifier.fillMaxWidth().padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            StereoIconButton(StereoIcons.Back, "Back", onBack)
            Text("AI playlist", style = MaterialTheme.typography.headlineMedium, modifier = Modifier.padding(start = 4.dp))
        }
        Text(
            "Describe the playlist you want. It is built only from songs in your library, and nothing is saved until you press Save.",
            color = TextSecondary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(top = 8.dp, bottom = 12.dp),
        )
        OutlinedTextField(
            vm.prompt, { vm.prompt = it.take(500) }, label = { Text("Prompt") },
            placeholder = { Text("90 minutes of upbeat 2000s indie for a road trip") },
            minLines = 3, maxLines = 6, enabled = !vm.loading, modifier = Modifier.fillMaxWidth(),
        )
        Column(Modifier.padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            EXAMPLES.forEach { ex ->
                Text(
                    ex, color = AccentText, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.clickable(enabled = !vm.loading) { vm.prompt = ex }.padding(vertical = 4.dp),
                )
            }
        }
        Text("Length", color = TextSecondary, modifier = Modifier.padding(top = 16.dp, bottom = 4.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            LengthChoice.entries.forEach { c ->
                FilterChip(vm.length == c, { vm.length = c }, label = { Text(c.label) }, enabled = !vm.loading)
            }
        }
        if (playingId != null) {
            Row(Modifier.fillMaxWidth().padding(top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Start from the playing song", modifier = Modifier.weight(1f))
                StereoSwitch(
                    vm.fromPlaying, { vm.fromPlaying = it }, enabled = !vm.loading,
                    colors = SwitchDefaults.colors(checkedTrackColor = Accent, checkedThumbColor = OnAccent),
                )
            }
        }
        vm.error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(top = 12.dp)) }
        if (vm.loading) {
            Row(Modifier.fillMaxWidth().padding(top = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(color = AccentText, modifier = Modifier.size(24.dp), strokeWidth = 2.dp)
                Text("Building your playlist...", modifier = Modifier.padding(start = 12.dp).weight(1f))
                QuietButton(onClick = vm::cancel) { Text("Cancel", color = TextSecondary) }
            }
        } else {
            Button(
                onClick = { vm.generate(container.radioApi, { container.aiPlaylistPrefs.activeEndpoint() }, playingId) },
                enabled = vm.prompt.isNotBlank() || (vm.fromPlaying && playingId != null),
                colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = OnAccent),
                modifier = Modifier.fillMaxWidth().padding(top = 20.dp),
            ) { Text("Generate") }
        }
    }
}

@Composable
private fun DraftScreen(vm: AiPlaylistViewModel, onSaved: (String) -> Unit) {
    val container = LocalContainer.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val songs = vm.songs.orEmpty()
    var confirmRegen by remember { mutableStateOf(false) }
    val playing by container.playback.state.collectAsState()

    fun regenerate() {
        val id = playing.mediaId?.takeIf { !it.startsWith("dj:") }
        vm.generate(container.radioApi, { container.aiPlaylistPrefs.activeEndpoint() }, id, regenerate = true)
    }
    fun save() {
        if (vm.saving || songs.isEmpty() || vm.name.isBlank()) return
        vm.saving = true
        val name = vm.name.trim()
        scope.launch {
            try {
                val created = container.requireClient().createPlaylist(name, songs.map { it.id })
                Toast.makeText(context, "Saved $name", Toast.LENGTH_SHORT).show()
                created?.id?.let(onSaved)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                vm.error = dev.dickey.stereo.data.AuthRepository.describe(e) // draft stays
                Toast.makeText(context, "Couldn't save: ${vm.error}", Toast.LENGTH_LONG).show()
            } finally {
                vm.saving = false
            }
        }
    }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 8.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            StereoIconButton(StereoIcons.Back, "Back to prompt", vm::discardDraft)
            Text("Draft", style = MaterialTheme.typography.headlineMedium, modifier = Modifier.weight(1f).padding(start = 4.dp))
            StereoIconButton(StereoIcons.Refresh, "Regenerate", { if (vm.edited) confirmRegen = true else regenerate() })
            QuietButton(onClick = ::save, enabled = !vm.saving && songs.isNotEmpty() && vm.name.isNotBlank()) { Text("Save", color = AccentText) }
        }
        OutlinedTextField(
            vm.name, { vm.name = it }, singleLine = true, label = { Text("Name") },
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
        )
        Text(
            dev.dickey.stereo.radio.DraftOps.summary(songs), color = TextSecondary, style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        )
        vm.warning?.let { Text(it, color = TextMuted, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp)) }
        vm.error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp)) }
        if (vm.loading) {
            Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(color = AccentText, modifier = Modifier.size(24.dp), strokeWidth = 2.dp)
                Text("Building your playlist...", modifier = Modifier.padding(start = 12.dp).weight(1f))
                QuietButton(onClick = vm::cancel) { Text("Cancel", color = TextSecondary) }
            }
        }
        if (songs.isEmpty()) {
            Text("The draft is empty. Go back and generate again.", color = TextSecondary, modifier = Modifier.padding(24.dp))
        }
        // No id keys on purpose: with them Compose keeps the first visible song anchored, so moving the top row down scrolls
        // the list and the song that moved up disappears above the viewport.
        LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
            itemsIndexed(songs) { i, s ->
                Row(Modifier.groupRow(i, songs.size).fillMaxWidth().padding(start = 12.dp, end = 0.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    SongThumb(s.coverArt)
                    Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                        Text(s.title.ifBlank { "Unknown title" }, maxLines = 1, overflow = TextOverflow.Ellipsis, color = TextPrimary)
                        Text(s.artist, maxLines = 1, overflow = TextOverflow.Ellipsis, color = TextSecondary, style = MaterialTheme.typography.bodySmall)
                        s.reason?.takeIf { it.isNotBlank() }?.let {
                            Text(it, maxLines = 1, overflow = TextOverflow.Ellipsis, color = TextMuted, style = MaterialTheme.typography.labelSmall)
                        }
                    }
                    StereoIconButton(StereoIcons.ChevronUp, "Move up", { vm.move(i, -1) }, tint = if (i > 0) TextSecondary else TextMuted, size = 40.dp)
                    StereoIconButton(StereoIcons.ChevronDown, "Move down", { vm.move(i, 1) }, tint = if (i < songs.lastIndex) TextSecondary else TextMuted, size = 40.dp)
                    StereoIconButton(StereoIcons.Close, "Remove", { vm.remove(i) }, tint = TextSecondary, size = 40.dp)
                }
            }
        }
    }
    if (confirmRegen) {
        AlertDialog(
            onDismissRequest = { confirmRegen = false }, containerColor = Raised,
            title = { Text("Regenerate?") },
            text = { Text("Your changes to this draft will be replaced.", color = TextSecondary) },
            confirmButton = { QuietButton(onClick = { confirmRegen = false; regenerate() }) { Text("Regenerate", color = AccentText) } },
            dismissButton = { QuietButton(onClick = { confirmRegen = false }) { Text("Cancel", color = TextSecondary) } },
        )
    }
}
