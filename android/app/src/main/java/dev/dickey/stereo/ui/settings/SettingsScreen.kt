package dev.dickey.stereo.ui.settings

import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import dev.dickey.stereo.BuildConfig
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.download.DownloadPolicy
import dev.dickey.stereo.playback.Mode
import dev.dickey.stereo.playback.PREAMP_MAX
import dev.dickey.stereo.playback.QueueBuffer
import dev.dickey.stereo.playback.PREAMP_MIN
import dev.dickey.stereo.playback.StreamQuality
import dev.dickey.stereo.radio.AiEndpoint
import dev.dickey.stereo.ui.UiPrefs
import dev.dickey.stereo.ui.theme.AccentPrefs
import dev.dickey.stereo.ui.theme.ThemeMode
import dev.dickey.stereo.ui.theme.ThemePrefs
import dev.dickey.stereo.ui.theme.ThemeState
import kotlinx.coroutines.TimeoutCancellationException
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout

/** Where the public source lives. */
const val SOURCE_URL = "https://github.com/justinmdickey/stereo"

private enum class Page { Root, Navidrome, Radio, Ai, Licenses }

/**
 * Settings, to the suite standard: Servers, Playback, Downloads, Notifications, Stats, Appearance, About, Update. Server screens and
 * Licenses are pages of this screen (back goes to the root first). Everything saves at once; the only buttons are
 * Connect on a Server screen and the ones in dialogs.
 */
@Composable
fun SettingsScreen(onBack: (() -> Unit)? = null) {
    var page by rememberSaveable { mutableStateOf(Page.Root) }
    BackHandler(enabled = page != Page.Root) { page = Page.Root }
    val toRoot = { page = Page.Root }
    when (page) {
        Page.Root -> SettingsRoot(onBack, open = { page = it })
        Page.Navidrome -> NavidromeScreen(toRoot)
        Page.Radio -> RadioScreen(toRoot)
        Page.Ai -> AiScreen(toRoot)
        Page.Licenses -> LicencesScreen(toRoot)
    }
}

@Composable
private fun SettingsRoot(onBack: (() -> Unit)?, open: (Page) -> Unit) {
    Column(Modifier.fillMaxSize()) {
        SettingsHeader("Settings", onBack)
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            ServersSection(open)
            PlaybackSection()
            DownloadsSection()
            NotificationsSection()
            StatsSection()
            AppearanceSection()
            AboutSection(open)
            AppUpdateSection()
        }
    }
}

// ---- sections ----

private suspend fun navidromeStatus(container: dev.dickey.stereo.AppContainer): ServerStatus {
    val client = container.client() ?: return ServerStatus.NotSet
    return try { if (withTimeout(5_000) { client.ping() }) ServerStatus.Connected else ServerStatus.CantConnect } catch (e: TimeoutCancellationException) { ServerStatus.CantConnect } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Exception) { ServerStatus.CantConnect }
}

private suspend fun radioStatus(container: dev.dickey.stereo.AppContainer): ServerStatus {
    val url = container.radioPrefs.stationUrl()
    if (url.isBlank()) return ServerStatus.NotSet
    return if (ServerChecks.radio(container.http, url).isSuccess) ServerStatus.Connected else ServerStatus.CantConnect
}

/** "host" of an address, without the scheme and any trailing slash. */
fun hostOf(url: String): String = url.substringAfter("://").trimEnd('/')

@Composable
private fun ServersSection(open: (Page) -> Unit) {
    val container = LocalContainer.current
    val account = container.accountKey()
    val nav by produceState(ServerStatus.Checking, account) { value = navidromeStatus(container) }
    var station by remember { mutableStateOf<String?>(null) }
    val radio by produceState(ServerStatus.Checking) { station = container.radioPrefs.stationUrl(); value = radioStatus(container) }
    var custom by remember { mutableStateOf(false) }
    var picking by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) { custom = container.aiPlaylistPrefs.settings().custom }
    SettingsSection("Servers") {
        ServerRow("Navidrome", account.substringBefore('|').let { hostOf(it) } + account.substringAfter('|', "").takeIf { it.isNotEmpty() }?.let { " · $it" }.orEmpty(), nav) { open(Page.Navidrome) }
        ServerRow("Radio", station?.takeIf { it.isNotBlank() }?.let { hostOf(it) } ?: "Not set", radio) { open(Page.Radio) }
        ChoiceRow("AI model", if (custom) "Custom" else "Default") { picking = true }
    }
    if (picking) {
        PickerDialog(
            "AI model", listOf(false, true), custom, { if (it) "Custom" else "Default" },
            onPick = { toCustom ->
                scope.launch {
                    val st = container.aiPlaylistPrefs.settings()
                    if (!toCustom) { container.aiPlaylistPrefs.save(false, st.endpoint); custom = false }
                    else { if (st.endpoint.isComplete) { container.aiPlaylistPrefs.save(true, st.endpoint); custom = true }; open(Page.Ai) }
                }
            },
            onDismiss = { picking = false },
            note = "Default uses the radio server's model. Custom uses an OpenAI-compatible endpoint of your own.",
        )
    }
}

@Composable
private fun PlaybackSection() {
    val container = LocalContainer.current
    val policy = container.streamPolicy
    val version by policy.version.collectAsState()
    val prefs = container.replayGainPrefs
    val rgVersion by prefs.version.collectAsState()
    val st = remember(rgVersion) { prefs.settings }
    var picking by remember { mutableStateOf<String?>(null) } // "wifi" | "mobile" | "loudness" | "buffer"
    val buffer = container.bufferPrefs
    val bufferVersion by buffer.version.collectAsState()
    val on = st.mode != Mode.Off
    SettingsSection("Playback") {
        // `version` is read so the rows redraw after a change.
        ChoiceRow("Wi-Fi quality", policy.wifi.label.also { version }) { picking = "wifi" }
        ChoiceRow("Mobile quality", policy.mobile.label.also { version }) { picking = "mobile" }
        ChoiceRow("Loudness", st.mode.label) { picking = "loudness" }
        SliderRow(
            "Preamp", if (st.preampDb == 0.0) "0.0 dB" else "%+.1f dB".format(st.preampDb), st.preampDb.toFloat(), PREAMP_MIN.toFloat()..PREAMP_MAX.toFloat(),
            steps = ((PREAMP_MAX - PREAMP_MIN) / 0.5).toInt() - 1, enabled = on,
        ) { prefs.settings = st.copy(preampDb = Math.round(it * 2) / 2.0) }
        ToggleRow("Prevent clipping", st.preventClipping, enabled = on) { prefs.settings = st.copy(preventClipping = it) }
        ChoiceRow("Buffer ahead", QueueBuffer.label(buffer.count).also { bufferVersion }) { picking = "buffer" }
        ToggleRow("Buffer on mobile data", buffer.mobileData.also { bufferVersion }, enabled = buffer.count > 0) { buffer.mobileData = it }
    }
    val qualityNote = "Lower qualities use less data. Downloads are never converted."
    when (picking) {
        "wifi" -> PickerDialog("Wi-Fi quality", StreamQuality.entries, policy.wifi, { it.description }, { policy.wifi = it }, { picking = null }, note = qualityNote)
        "mobile" -> PickerDialog("Mobile quality", StreamQuality.entries, policy.mobile, { it.description }, { policy.mobile = it }, { picking = null }, note = qualityNote)
        "buffer" -> PickerDialog("Buffer ahead", QueueBuffer.CHOICES, buffer.count, { QueueBuffer.label(it) }, { buffer.count = it }, { picking = null }, note = "Fetches the next songs in the queue while you listen, so playback keeps going if the connection drops. Uses a little storage and is cleared automatically.")
        "loudness" -> PickerDialog("Loudness", Mode.entries, st.mode, { it.label }, { prefs.settings = st.copy(mode = it) }, { picking = null }, note = "Uses ReplayGain tags. Album keeps an album's own balance.")
    }
}

@Composable
private fun DownloadsSection() {
    val downloads = LocalContainer.current.downloads
    val scope = rememberCoroutineScope()
    val mobile by downloads.prefs.mobileData.collectAsState(initial = false)
    val stats by downloads.stats.collectAsState()
    var confirming by remember { mutableStateOf(false) }
    SettingsSection("Downloads") {
        ToggleRow("Use mobile data", mobile) { scope.launch { downloads.setMobileData(it) } }
        ActionRow(
            "Remove all downloads", "${stats.songs} song" + (if (stats.songs == 1) "" else "s") + " · " + DownloadPolicy.bytes(stats.bytes),
            destructive = true, enabled = stats.songs > 0, onClick = { confirming = true },
        )
    }
    if (confirming) {
        ConfirmDialog(
            "Remove all downloads?", "Frees ${DownloadPolicy.bytes(stats.bytes)} on this phone. Your library is not touched.", "Remove",
            onConfirm = { scope.launch { downloads.removeAll() } }, onDismiss = { confirming = false },
        )
    }
}

@Composable
private fun NotificationsSection() {
    val container = LocalContainer.current
    val context = LocalContext.current
    var alerts by remember { mutableStateOf(container.requestsPrefs.alertsEnabled) }
    val askNotifications = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { }
    SettingsSection("Notifications") {
        ToggleRow(dev.dickey.stereo.radio.Requests.SETTING, alerts) { on ->
            alerts = on
            container.requestsPrefs.alertsEnabled = on
            dev.dickey.stereo.requests.RequestAlerts.schedule(context, on)
            if (on) {
                dev.dickey.stereo.requests.RequestAlerts.pollNow(context)
                // Android 13+: the permission is asked for when the setting is on.
                if (!dev.dickey.stereo.requests.RequestAlerts.canNotify(context)) askNotifications.launch(android.Manifest.permission.POST_NOTIFICATIONS)
            }
        }
    }
}

/** Only there once the Spotify history is imported, on a stats service that can leave it out. */
@Composable
private fun StatsSection() {
    val container = LocalContainer.current
    val setting by container.statsPrefs.spotify.collectAsState()
    LaunchedEffect(Unit) { container.stats.coverage() }
    if (!setting.offered(container.accountKey())) return
    SettingsSection("Stats") {
        ToggleRow("Include Spotify history", setting.include) { on ->
            container.statsPrefs.setSpotify(on)
            container.uiScope.launch { container.stats.refreshDaily() } // so Home and Stats have numbers for it, also offline
        }
    }
}

@Composable
private fun AppearanceSection() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var pickingTheme by remember { mutableStateOf(false) }
    val theme = ThemeState.mode
    SettingsSection("Appearance") {
        ChoiceRow("Theme", theme.label) { pickingTheme = true }
        AccentRow { argb ->
            AccentPrefs.save(UiPrefs.of(context), argb)
            // The widgets are drawn by another process path: redraw them in the new colour.
            scope.launch { dev.dickey.stereo.widget.WidgetUpdater.redraw(context.applicationContext) }
        }
    }
    if (pickingTheme) {
        PickerDialog("Theme", ThemeMode.entries, theme, { it.label }, {
            ThemePrefs.save(UiPrefs.of(context), it)
            scope.launch { dev.dickey.stereo.widget.WidgetUpdater.redraw(context.applicationContext) }
        }, { pickingTheme = false })
    }
}

@Composable
private fun AboutSection(open: (Page) -> Unit) {
    val context = LocalContext.current
    SettingsSection("About") {
        OpenRow("Source") { runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, SOURCE_URL.toUri()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } }
        OpenRow("Licenses") { open(Page.Licenses) }
    }
}

/** Always last. Opening Settings looks for a new release when the last look is over six hours old. */
@Composable
private fun AppUpdateSection() {
    val updates = LocalContainer.current.updates
    val state by updates.state.collectAsState()
    LaunchedEffect(Unit) { updates.checkIfDue() }
    UpdateSection(state, BuildConfig.VERSION_NAME, onCheck = updates::checkNow, onAct = updates::onTap, onCancel = updates::cancelInstall)
}

// ---- server screens ----

@Composable
private fun NavidromeScreen(onBack: () -> Unit) {
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    val creds = (container.sessionState.collectAsState().value as? dev.dickey.stereo.data.SessionState.SignedIn)?.credentials
    var address by remember { mutableStateOf(creds?.serverUrl.orEmpty()) }
    var status by remember { mutableStateOf(ServerStatus.Checking) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirm by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { status = navidromeStatus(container) }
    ServerScreen(
        title = "Navidrome", status = status, connecting = busy, error = error, onBack = onBack,
        fields = listOf(
            ServerField("Address", address, { address = it; error = null }, placeholder = "https://server.example.com", keyboard = KeyboardType.Uri),
            ServerField("Username", creds?.username.orEmpty(), readOnly = true),
        ),
        connectEnabled = creds != null && address.isNotBlank(),
        onConnect = {
            val c = creds ?: return@ServerScreen
            busy = true; error = null
            scope.launch {
                // Same account, new address: signIn tests first and saves only when the server answers, so nothing is lost on failure.
                val r = container.auth.signIn(address, c.username, c.password)
                r.onSuccess { status = ServerStatus.Connected; address = it.serverUrl }
                r.onFailure { error = ServerErrors.describe(it, "Navidrome"); status = ServerStatus.CantConnect }
                busy = false
            }
        },
        footer = { ActionRow("Sign out", destructive = true) { confirm = true } },
    )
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
private fun RadioScreen(onBack: () -> Unit) {
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    var saved by remember { mutableStateOf("") }
    var address by remember { mutableStateOf("") }
    var status by remember { mutableStateOf(ServerStatus.Checking) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirm by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        saved = container.radioPrefs.stationUrl(); address = saved
        status = radioStatus(container)
    }
    ServerScreen(
        title = "Radio", status = status, connecting = busy, error = error, onBack = onBack,
        fields = listOf(ServerField("Address", address, { address = it; error = null }, placeholder = "https://radio.example.com", keyboard = KeyboardType.Uri)),
        connectEnabled = address.isNotBlank(),
        onConnect = {
            busy = true; error = null
            scope.launch {
                val url = dev.dickey.stereo.data.AuthRepository.normalizeUrl(address).orEmpty()
                error = connectThenSave(
                    check = { ServerChecks.radio(container.http, address) },
                    save = { container.setRadioStationUrl(url); saved = url; address = url; status = ServerStatus.Connected },
                    describe = { ServerErrors.describe(it, "Radio") },
                )
                if (error != null) status = if (saved.isBlank()) ServerStatus.NotSet else status
                busy = false
            }
        },
        footer = if (saved.isNotBlank()) ({ ActionRow("Remove", destructive = true) { confirm = true } }) else null,
    )
    if (confirm) {
        ConfirmDialog(
            "Remove the radio server?", "Stereo FM, Discover and requests stay hidden until you add one again.", "Remove",
            onConfirm = { scope.launch { container.setRadioStationUrl(null); saved = ""; address = ""; status = ServerStatus.NotSet } },
            onDismiss = { confirm = false },
        )
    }
}

@Composable
private fun AiScreen(onBack: () -> Unit) {
    val container = LocalContainer.current
    val scope = rememberCoroutineScope()
    var address by remember { mutableStateOf("") }
    var model by remember { mutableStateOf("") }
    var typedKey by remember { mutableStateOf("") }
    var savedKey by remember { mutableStateOf("") }
    var status by remember { mutableStateOf(ServerStatus.NotSet) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirm by remember { mutableStateOf(false) }
    var configured by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        val st = container.aiPlaylistPrefs.settings()
        address = st.endpoint.baseUrl; model = st.endpoint.model; savedKey = st.endpoint.apiKey; configured = st.endpoint.isComplete
        if (st.endpoint.baseUrl.isNotBlank()) { status = ServerStatus.Checking; status = if (ServerChecks.aiModels(container.http, st.endpoint.baseUrl, st.endpoint.apiKey).isSuccess) ServerStatus.Connected else ServerStatus.CantConnect }
    }
    ServerScreen(
        title = "AI model", status = status, connecting = busy, error = error, onBack = onBack,
        fields = listOf(
            ServerField("Address", address, { address = it; error = null }, placeholder = "https://ai.example.com/v1", keyboard = KeyboardType.Uri),
            ServerField("Model", model, { model = it; error = null }),
            ServerField("API key", typedKey, { typedKey = it; error = null }, placeholder = if (savedKey.isNotEmpty()) "Saved" else "Optional", secret = true),
        ),
        connectEnabled = address.isNotBlank() && model.isNotBlank(),
        onConnect = {
            busy = true; error = null
            val key = typedKey.ifEmpty { savedKey }
            scope.launch {
                val url = dev.dickey.stereo.data.AuthRepository.normalizeUrl(address).orEmpty()
                error = connectThenSave(
                    check = { ServerChecks.aiModels(container.http, address, key) },
                    save = {
                        container.aiPlaylistPrefs.save(true, AiEndpoint(url, model.trim(), key))
                        address = url; savedKey = key; typedKey = ""; configured = true; status = ServerStatus.Connected
                    },
                    describe = { ServerErrors.describe(it, "model", ServerErrors.Refused.Key) },
                )
                if (error != null) status = ServerStatus.CantConnect
                busy = false
            }
        },
        footer = if (configured) ({ ActionRow("Remove", destructive = true) { confirm = true } }) else null,
    )
    if (confirm) {
        ConfirmDialog(
            "Remove the custom model?", "AI playlists go back to the radio server's default model.", "Remove",
            onConfirm = {
                scope.launch {
                    container.aiPlaylistPrefs.save(false, AiEndpoint("", "", ""))
                    address = ""; model = ""; savedKey = ""; typedKey = ""; configured = false; status = ServerStatus.NotSet
                }
            },
            onDismiss = { confirm = false },
        )
    }
}
