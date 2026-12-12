package dev.dickey.stereo.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import dev.dickey.stereo.ui.UiPrefs
import dev.dickey.stereo.ui.theme.AccentColor
import dev.dickey.stereo.ui.theme.AccentPrefs
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextPrimary
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import dev.dickey.stereo.ui.components.StereoSwitch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import dev.dickey.stereo.BuildConfig
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.R
import dev.dickey.stereo.download.DownloadPolicy
import dev.dickey.stereo.playback.Mode
import dev.dickey.stereo.playback.PREAMP_MAX
import dev.dickey.stereo.playback.PREAMP_MIN
import dev.dickey.stereo.playback.StreamQuality
import dev.dickey.stereo.radio.AiEndpoint
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.update.UpdateState
import kotlinx.coroutines.launch

/** One-line text for the "Check for updates" row. */
fun updateSummary(s: UpdateState): String = when (s) {
    UpdateState.Disabled -> "Not available in debug builds"
    UpdateState.Idle -> "Tap to check"
    UpdateState.Checking -> "Checking…"
    is UpdateState.UpToDate -> "You are up to date"
    is UpdateState.Available -> "Version ${s.info.version} is available. Tap to install"
    is UpdateState.Downloading -> "Downloading ${s.info.version}…"
    is UpdateState.NeedsInstallPermission -> "Allow installs from Stereo, then tap again"
    is UpdateState.Installing -> "Installing ${s.info.version}…"
    is UpdateState.AwaitingConfirmation -> "Waiting for you to confirm the install"
    is UpdateState.Failed -> s.message
}

/*
 * Row vocabulary (shared with the Linux Preferences page, see docs/design.md "Settings"):
 *  - toggle:   Switch on the right
 *  - choice:   current value on the right + chevron, opens a picker
 *  - text:     current value as the second line + chevron, opens an editor
 *  - action:   title in the accent colour, no chevron (red when it destroys something, and then it confirms first)
 *  - info:     muted, flat, no ripple, value on the right
 */

@Composable
fun SettingsScreen() {
    val container = LocalContainer.current
    val update by container.updates.state.collectAsState()

    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
        Text("Settings", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(16.dp))
        AppearanceSection()
        PlaybackSection()
        SteadyLoudnessSection()
        DownloadsSection()
        RadioAndAiSection()
        AccountSection()
        if (update != UpdateState.Disabled) UpdatesSection(update)
        AboutSection()
        androidx.compose.foundation.layout.Spacer(Modifier.padding(bottom = 24.dp))
    }
}

// ---- building blocks ----

@Composable
private fun Section(title: String, footer: String? = null, content: @Composable () -> Unit) {
    Text(
        title, color = Accent, style = MaterialTheme.typography.labelLarge,
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 20.dp, bottom = 4.dp),
    )
    content()
    if (footer != null) {
        Text(footer, color = TextSecondary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
    }
}

@Composable
private fun Row3(
    title: String, summary: String? = null, titleColor: Color = MaterialTheme.colorScheme.onBackground,
    onClick: (() -> Unit)? = null, trailing: (@Composable () -> Unit)? = null,
) {
    ListItem(
        modifier = if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier,
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        headlineContent = { Text(title, color = titleColor) },
        supportingContent = summary?.takeIf { it.isNotEmpty() }?.let { { Text(it, color = TextSecondary, style = MaterialTheme.typography.bodySmall, maxLines = 2) } },
        trailingContent = trailing,
    )
}

@Composable
private fun Chevron() {
    Icon(painterResource(R.drawable.ic_chevron_right), contentDescription = null, tint = TextSecondary)
}

/** A choice: the current value and a chevron. */
@Composable
private fun ChoiceRow(title: String, summary: String? = null, value: String, enabled: Boolean = true, onClick: () -> Unit) {
    Row3(
        title, summary, titleColor = if (enabled) MaterialTheme.colorScheme.onBackground else TextSecondary,
        onClick = if (enabled) onClick else null,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(value, color = TextSecondary, style = MaterialTheme.typography.bodyMedium)
            Chevron()
        }
    }
}

/** A text setting: the current value is the second line, a chevron says it opens an editor. */
@Composable
private fun TextRow(title: String, value: String, onClick: () -> Unit) {
    Row3(title, value, onClick = onClick) { Chevron() }
}

@Composable
private fun ToggleRow(title: String, summary: String, checked: Boolean, enabled: Boolean = true, onChange: (Boolean) -> Unit) {
    Row3(title, summary, titleColor = if (enabled) MaterialTheme.colorScheme.onBackground else TextSecondary, onClick = if (enabled) ({ onChange(!checked) }) else null) {
        StereoSwitch(
            checked = checked, onCheckedChange = if (enabled) onChange else null, enabled = enabled,
            colors = SwitchDefaults.colors(checkedTrackColor = Accent, checkedThumbColor = OnAccent),
        )
    }
}

/** Read-only: muted, no ripple, no chevron. */
@Composable
private fun InfoRow(title: String, value: String) {
    ListItem(
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        headlineContent = { Text(title, color = TextSecondary) },
        trailingContent = { Text(value, color = MaterialTheme.colorScheme.onBackground, style = MaterialTheme.typography.bodyMedium) },
    )
}

@Composable
private fun ActionRow(title: String, summary: String? = null, destructive: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    Row3(
        title, summary,
        titleColor = when { !enabled -> TextSecondary; destructive -> MaterialTheme.colorScheme.error; else -> Accent },
        onClick = if (enabled) onClick else null,
    )
}

@Composable
private fun <T> PickerDialog(title: String, options: List<T>, selected: T, label: (T) -> String, onPick: (T) -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = Raised,
        title = { Text(title) },
        text = {
            Column {
                options.forEach { o ->
                    Row(Modifier.fillMaxWidth().clickable { onPick(o); onDismiss() }.padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                        RadioButton(selected = o == selected, onClick = null, colors = RadioButtonDefaults.colors(selectedColor = Accent))
                        Text(label(o), Modifier.padding(start = 12.dp))
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Close", color = TextSecondary) } },
    )
}

/** One field in a dialog. [neutral] is an optional third button (Reset, Remove). */
@Composable
private fun EditDialog(
    title: String, help: String?, initial: String, label: String, secret: Boolean = false, placeholder: String? = null,
    neutral: Pair<String, () -> Unit>? = null, onSave: (String) -> Unit, onDismiss: () -> Unit,
) {
    var text by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = Raised,
        title = { Text(title) },
        text = {
            Column {
                if (help != null) Text(help, color = TextSecondary, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(bottom = 12.dp))
                OutlinedTextField(
                    value = text, onValueChange = { text = it }, singleLine = true, label = { Text(label) },
                    placeholder = placeholder?.let { { Text(it) } },
                    visualTransformation = if (secret) PasswordVisualTransformation() else androidx.compose.ui.text.input.VisualTransformation.None,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = { TextButton(onClick = { onSave(text); onDismiss() }, enabled = text.isNotBlank()) { Text("Save", color = Accent) } },
        dismissButton = {
            Row {
                if (neutral != null) TextButton(onClick = { neutral.second(); onDismiss() }) { Text(neutral.first, color = TextSecondary) }
                TextButton(onClick = onDismiss) { Text("Cancel", color = TextSecondary) }
            }
        },
    )
}

@Composable
private fun ConfirmDialog(title: String, text: String, confirm: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = Raised,
        title = { Text(title) }, text = { Text(text, color = TextSecondary) },
        confirmButton = { TextButton(onClick = { onDismiss(); onConfirm() }) { Text(confirm, color = MaterialTheme.colorScheme.error) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel", color = TextSecondary) } },
    )
}

// ---- sections ----

/** Streaming quality: one choice on Wi-Fi, one on mobile (or any metered) data. */
/** Eight round swatches; the picked one has a ring and a check. Applies at once, everywhere the accent shows. */
@Composable
private fun AppearanceSection() {
    val context = androidx.compose.ui.platform.LocalContext.current
    val scope = rememberCoroutineScope()
    val current = dev.dickey.stereo.ui.theme.AccentState.argb
    Section("Appearance") {
        Text("Accent", color = MaterialTheme.colorScheme.onBackground, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = 8.dp),
            horizontalArrangement = androidx.compose.foundation.layout.Arrangement.SpaceBetween,
        ) {
            AccentColor.SWATCHES.forEach { (name, argb) ->
                val on = argb == current
                Box(
                    Modifier.size(40.dp).clip(CircleShape)
                        .then(if (on) Modifier.border(2.dp, TextPrimary, CircleShape) else Modifier)
                        .padding(5.dp).clip(CircleShape).background(androidx.compose.ui.graphics.Color(argb))
                        .semantics { contentDescription = if (on) "$name, selected" else name; role = androidx.compose.ui.semantics.Role.RadioButton; selected = on }
                        .clickable {
                            AccentPrefs.save(UiPrefs.of(context), argb)
                            // The widgets are drawn by another process path: redraw them in the new colour.
                            scope.launch { dev.dickey.stereo.widget.WidgetUpdater.redraw(context.applicationContext) }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    if (on) Icon(StereoIcons.Check, contentDescription = null, tint = androidx.compose.ui.graphics.Color(AccentColor.onAccent(argb)), modifier = Modifier.size(20.dp))
                }
            }
        }
    }
}

@Composable
private fun PlaybackSection() {
    val policy = LocalContainer.current.streamPolicy
    val version by policy.version.collectAsState()
    var picking by remember { mutableStateOf<Boolean?>(null) } // true = Wi-Fi, false = mobile
    Section("Playback", footer = "Lower qualities are converted to Opus by the server and use less data. Downloads are never converted.") {
        // `version` is read so the rows redraw after a change.
        ChoiceRow("Quality on Wi-Fi", value = policy.wifi.description.also { version }, onClick = { picking = true })
        ChoiceRow("Quality on mobile data", value = policy.mobile.description.also { version }, onClick = { picking = false })
    }
    picking?.let { wifi ->
        PickerDialog(
            if (wifi) "Quality on Wi-Fi" else "Quality on mobile data", StreamQuality.entries, if (wifi) policy.wifi else policy.mobile,
            { it.description }, { if (wifi) policy.wifi = it else policy.mobile = it }, { picking = null },
        )
    }
}

/** Steady loudness (ReplayGain). Same wording as the Linux app. Applies to the song playing at once. */
@Composable
private fun SteadyLoudnessSection() {
    val prefs = LocalContainer.current.replayGainPrefs
    val version by prefs.version.collectAsState()
    val st = remember(version) { prefs.settings }
    var picking by remember { mutableStateOf(false) }
    val on = st.mode != Mode.Off
    Section("Steady loudness", footer = "Uses ReplayGain tags from your library. Album keeps an album's own balance.") {
        ChoiceRow(
            "Mode", "Evens out quiet and loud songs",
            value = st.mode.label, onClick = { picking = true },
        )
        Row3(
            "Preamp", "Raise or lower every song, in dB",
            titleColor = if (on) MaterialTheme.colorScheme.onBackground else TextSecondary,
        ) { Text("%+.1f dB".format(st.preampDb), color = TextSecondary) }
        Slider(
            value = st.preampDb.toFloat(), onValueChange = { prefs.settings = st.copy(preampDb = (Math.round(it * 2) / 2.0)) }, enabled = on,
            valueRange = PREAMP_MIN.toFloat()..PREAMP_MAX.toFloat(), steps = ((PREAMP_MAX - PREAMP_MIN) / 0.5).toInt() - 1,
            colors = SliderDefaults.colors(thumbColor = Accent, activeTrackColor = Accent),
            modifier = Modifier.padding(horizontal = 16.dp),
        )
        ToggleRow("Prevent clipping", "Never boost a song past its loudest peak", st.preventClipping, enabled = on) { prefs.settings = st.copy(preventClipping = it) }
    }
    if (picking) PickerDialog("Steady loudness mode", Mode.entries, st.mode, { it.label }, { prefs.settings = st.copy(mode = it) }, { picking = false })
}

@Composable
private fun DownloadsSection() {
    val downloads = LocalContainer.current.downloads
    val scope = rememberCoroutineScope()
    val mobile by downloads.prefs.mobileData.collectAsState(initial = false)
    val stats by downloads.stats.collectAsState()
    var confirming by remember { mutableStateOf(false) }
    Section("Downloads") {
        ToggleRow("Download over mobile data", if (mobile) "Downloads run on any connection" else "Downloads wait for Wi-Fi", mobile) { scope.launch { downloads.setMobileData(it) } }
        ActionRow(
            "Remove all downloads",
            "${stats.songs} song" + (if (stats.songs == 1) "" else "s") + ", " + DownloadPolicy.bytes(stats.bytes),
            destructive = true, enabled = stats.songs > 0, onClick = { confirming = true },
        )
    }
    if (confirming) {
        ConfirmDialog(
            "Remove all downloads?", "Frees ${DownloadPolicy.bytes(stats.bytes)} on this phone. Your playlists and albums on the server are not touched.", "Remove",
            onConfirm = { scope.launch { downloads.removeAll() } }, onDismiss = { confirming = false },
        )
    }
}

/** The Radio tab's station server, and which model builds AI playlists. */
@Composable
private fun RadioAndAiSection() {
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    var station by remember { mutableStateOf("") }
    val context = androidx.compose.ui.platform.LocalContext.current
    var alerts by remember { mutableStateOf(container.requestsPrefs.alertsEnabled) }
    val askNotifications = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.RequestPermission()) { }
    var editing by remember { mutableStateOf<String?>(null) } // "station" | "ai-mode" | "url" | "model" | "key"
    LaunchedEffect(Unit) { station = container.radioPrefs.stationUrl() }

    var custom by remember { mutableStateOf(false) }
    var baseUrl by remember { mutableStateOf("") }
    var model by remember { mutableStateOf("") }
    var savedKey by remember { mutableStateOf("") }
    var loaded by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        val st = container.aiPlaylistPrefs.settings()
        custom = st.custom; baseUrl = st.endpoint.baseUrl; model = st.endpoint.model; savedKey = st.endpoint.apiKey; loaded = true
    }
    fun persist(c: Boolean = custom, url: String = baseUrl, m: String = model, key: String = savedKey) {
        if (!loaded) return
        custom = c; baseUrl = url; model = m; savedKey = key
        scope.launch { container.aiPlaylistPrefs.save(c, AiEndpoint(url, m, key)) }
    }

    Section("Radio and AI", footer = "The radio server builds Stereo FM and signs in with your Navidrome account. The default AI model is the radio server's; your library stays on your server either way.") {
        TextRow("Radio station server", station.ifEmpty { "Not set" }) { editing = "station" }
        ToggleRow(dev.dickey.stereo.radio.Requests.SETTING, dev.dickey.stereo.radio.Requests.SETTING_SUMMARY, alerts) { on ->
            alerts = on
            container.requestsPrefs.alertsEnabled = on
            dev.dickey.stereo.requests.RequestAlerts.schedule(context, on)
            if (on) {
                dev.dickey.stereo.requests.RequestAlerts.pollNow(context)
                // Android 13+: the permission is asked for when the setting is on.
                if (!dev.dickey.stereo.requests.RequestAlerts.canNotify(context)) askNotifications.launch(android.Manifest.permission.POST_NOTIFICATIONS)
            }
        }
        ChoiceRow("AI playlist model", "Which model builds AI playlists", if (custom) "Custom" else "Default") { editing = "ai-mode" }
        if (custom) {
            TextRow("Base URL", baseUrl.ifEmpty { "Not set" }) { editing = "url" }
            TextRow("Model name", model.ifEmpty { "Not set" }) { editing = "model" }
            TextRow("API key", if (savedKey.isNotEmpty()) "Saved, stored encrypted on this phone" else "Not set") { editing = "key" }
        }
    }
    val close = { editing = null }
    when (editing) {
        "station" -> EditDialog(
            "Radio station server", "The optional, self-hosted server that builds Stereo FM, requests, Discover and AI playlists. It signs in with your Navidrome account.", station, "Station URL", placeholder = "http://radio.example:8410",
            neutral = "Clear" to { scope.launch { container.setRadioStationUrl(null); station = container.radioPrefs.stationUrl() } },
            onSave = { scope.launch { container.setRadioStationUrl(it); station = container.radioPrefs.stationUrl() } }, onDismiss = close,
        )
        "ai-mode" -> PickerDialog("AI playlist model", listOf(false, true), custom, { if (it) "Custom endpoint" else "Default (Stereo radio server)" }, { persist(c = it) }, close)
        "url" -> EditDialog("Base URL", "An OpenAI-compatible endpoint.", baseUrl, "Base URL", placeholder = "https://example.com/v1", onSave = { persist(url = it.trim()) }, onDismiss = close)
        "model" -> EditDialog("Model name", null, model, "Model", onSave = { persist(m = it.trim()) }, onDismiss = close)
        "key" -> EditDialog(
            "API key", "Sent only with your own AI playlist requests. Leave it as is to keep the saved key.", "", "API key", secret = true,
            neutral = if (savedKey.isNotEmpty()) "Remove" to { persist(key = "") } else null,
            onSave = { persist(key = it.trim()) }, onDismiss = close,
        )
    }
}

@Composable
private fun AccountSection() {
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    val account = container.accountKey()
    var confirm by remember { mutableStateOf(false) }
    Section("Account") {
        InfoRow("Server", account.substringBefore('|'))
        InfoRow("Signed in as", account.substringAfter('|'))
        ActionRow("Sign out", destructive = true) { confirm = true }
    }
    if (confirm) {
        ConfirmDialog(
            "Sign out?", "This stops playback and deletes the songs downloaded to this phone.", "Sign out",
            onConfirm = {
                scope.launch {
                    container.playback.stopAndClear()
                    container.downloads.removeAll() // downloads belong to the account that made them
                    container.auth.signOut()
                }
            },
            onDismiss = { confirm = false },
        )
    }
}

@Composable
private fun UpdatesSection(update: UpdateState) {
    val container = LocalContainer.current
    Section("Updates") {
        if (update is UpdateState.AwaitingConfirmation) {
            ActionRow("Install now", updateSummary(update), onClick = container.updates::launchConfirm)
        } else {
            ActionRow("Check for updates", updateSummary(update), enabled = update != UpdateState.Checking, onClick = container.updates::onTap)
        }
        if (update is UpdateState.AwaitingConfirmation || update is UpdateState.Installing) {
            ActionRow("Cancel", "Stop this install and start over", onClick = container.updates::cancelInstall)
        }
    }
}

@Composable
private fun AboutSection() {
    Section("About") {
        InfoRow("Version", BuildConfig.VERSION_NAME)
    }
}
