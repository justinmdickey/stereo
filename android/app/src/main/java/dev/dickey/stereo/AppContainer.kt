package dev.dickey.stereo

import android.content.Context
import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.Credentials
import dev.dickey.stereo.data.MixRepository
import dev.dickey.stereo.data.SessionState
import dev.dickey.stereo.data.SessionStore
import androidx.room.Room
import dev.dickey.stereo.download.DownloadDatabase
import dev.dickey.stereo.download.DownloadPrefs
import dev.dickey.stereo.download.DownloadRepository
import dev.dickey.stereo.playback.PlaybackController
import dev.dickey.stereo.playback.QueueStore
import dev.dickey.stereo.radio.RadioApi
import dev.dickey.stereo.radio.RadioPrefs
import dev.dickey.stereo.radio.RadioSession
import dev.dickey.stereo.update.DataStoreUpdatePrefs
import dev.dickey.stereo.update.GitHubUpdateSource
import dev.dickey.stereo.update.PackageInstallerApkInstaller
import dev.dickey.stereo.update.UpdateManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.OkHttpClient
import java.io.File
import java.util.concurrent.TimeUnit

/** Manual DI, same shape as frigate-android: everything lazy so Application.onCreate stays cheap. */
class AppContainer(val context: Context) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    /** For UI-started server writes that must outlive the dialog that started them (add to playlist). Main, so toasts work. */
    val uiScope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    /** Playlists deleted this session; screens drop them before the server's list catches up. */
    val hiddenPlaylists = dev.dickey.stereo.data.HiddenPlaylists()

    val http: OkHttpClient by lazy {
        OkHttpClient.Builder().connectTimeout(10, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build()
    }

    private val sessionStore by lazy {
        SessionStore(PreferenceDataStoreFactory.create { File(context.filesDir, "datastore/session.preferences_pb") }, dev.dickey.stereo.data.KeystoreCipher())
            .also { st -> scope.launch { runCatching { st.migrate() } } }
    }
    private val updateDataStore by lazy {
        PreferenceDataStoreFactory.create { File(context.filesDir, "datastore/update.preferences_pb") }
    }

    val auth: AuthRepository by lazy { AuthRepository(sessionStore, http) }

    val sessionState: StateFlow<SessionState> by lazy {
        sessionStore.credentials
            .map { if (it == null) SessionState.SignedOut else SessionState.SignedIn(it) }
            .stateIn(scope, SharingStarted.Eagerly, SessionState.Loading)
    }

    @Volatile private var cached: Pair<Credentials, SubsonicClient>? = null

    /** The client for the signed-in account, or null when signed out. Rebuilt when the credentials change. */
    fun client(): SubsonicClient? {
        val creds = (sessionState.value as? SessionState.SignedIn)?.credentials ?: return null
        cached?.takeIf { it.first == creds }?.let { return it.second }
        return SubsonicClient(creds.serverUrl, creds.username, creds.password, http).also { cached = creds to it }
    }

    /** Keys per-screen ViewModels so a second account never sees the first one's cached screens. */
    fun accountKey(): String = (sessionState.value as? SessionState.SignedIn)?.credentials?.let { "${it.serverUrl}|${it.username}" }.orEmpty()

    /** For background work that may start before the session has loaded from disk. Null when signed out. */
    suspend fun awaitClient(): SubsonicClient? {
        withTimeoutOrNull(10_000) { sessionState.first { it !is SessionState.Loading } }
        return client()
    }

    fun requireClient(): SubsonicClient = client() ?: error("Not signed in")

    /** Lyrics lookups (Navidrome, then LRCLIB) with the 30-day / 7-day cache in the app cache dir. Only called while the Lyrics view is open. */
    suspend fun loadLyrics(q: dev.dickey.stereo.lyrics.Query): dev.dickey.stereo.lyrics.Outcome {
        val c = awaitClient() ?: return dev.dickey.stereo.lyrics.Outcome.Failed("signed out")
        val key = accountKey()
        return dev.dickey.stereo.lyrics.loadLyrics(
            dev.dickey.stereo.lyrics.ApiFetch(c, key, http), q,
            dev.dickey.stereo.lyrics.cachePath(File(context.cacheDir, "lyrics"), key, q.songId),
            System.currentTimeMillis() / 1000,
        )
    }

    /** Generated mixes (Rediscover, Daily Mixes...), cached for the day. */
    val mixes: MixRepository by lazy { MixRepository(client = { client() }, account = { accountKey() }, genreStore = {
        genres.load()
        genres.store.value ?: kotlinx.coroutines.withTimeoutOrNull(4000) { genres.refreshIfStale(); genres.store.value }
    }) }

    /** Offline downloads: Room index of what is on the phone, the pins, and the WorkManager sync. */
    val downloads: DownloadRepository by lazy {
        val db = Room.databaseBuilder(context, DownloadDatabase::class.java, "downloads.db").build()
        val prefs = DownloadPrefs(PreferenceDataStoreFactory.create { File(context.filesDir, "datastore/downloads.preferences_pb") })
        val dir = context.getExternalFilesDir("music") ?: File(context.filesDir, "music")
        DownloadRepository(context, scope, db.dao(), prefs, dir)
    }

    /** Streaming quality (Wi-Fi / mobile settings) and the network check; used by the player's data source. */
    val streamPolicy: dev.dickey.stereo.playback.StreamPolicy by lazy { dev.dickey.stereo.playback.StreamPolicy(context) }

    /** "Buffer ahead" settings, and the bounded on-disk cache the player and the prefetcher share (one instance per process). */
    val bufferPrefs: dev.dickey.stereo.playback.BufferPrefs by lazy { dev.dickey.stereo.playback.BufferPrefs(context) }
    val queueBuffer: dev.dickey.stereo.playback.QueueBufferCache by lazy { dev.dickey.stereo.playback.QueueBufferCache(context) }

    /** Steady loudness (ReplayGain) settings; the player service reads them, Settings writes them. */
    val replayGainPrefs: dev.dickey.stereo.playback.ReplayGainPrefs by lazy { dev.dickey.stereo.playback.ReplayGainPrefs(context) }

    /** Set by the home-screen widget (via MainActivity) to open Now Playing; the shell consumes it. */
    val openNowPlaying = kotlinx.coroutines.flow.MutableStateFlow(false)

    /** Plays a downloaded song from its file instead of streaming it. */
    val playback: PlaybackController by lazy {
        PlaybackController(
            context,
            CoroutineScope(SupervisorJob() + Dispatchers.Main),
            localPath = { downloads.localPath(it) },
            store = QueueStore(File(context.filesDir, "playback/queue.json")),
            client = { awaitClient() },
            account = { accountKey() },
            policy = streamPolicy,
        )
    }

    /** Finished plays waiting to be reported to the server (offline plays are kept and retried, not dropped). */
    val playReporter: dev.dickey.stereo.playback.PlayReporter by lazy {
        dev.dickey.stereo.playback.PlayReporter(
            store = dev.dickey.stereo.playback.PendingPlayStore(File(context.filesDir, "playback/pending_plays.json")),
            send = { id, timeMs ->
                val api = awaitClient() ?: throw java.io.IOException("signed out")
                api.scrobble(id, submission = true, timeMs = timeMs)
            },
            account = { accountKey() },
            sendStats = { events -> awaitClient(); statsApi.postPlays(events) },
        )
    }

    /** The stats service under the server URL (`/stereo-stats`), signed in like Subsonic. */
    val statsApi: dev.dickey.stereo.stats.StatsApi by lazy { statsApi(ownOnly = false) }

    private fun statsApi(ownOnly: Boolean) = dev.dickey.stereo.stats.StatsApi(
        http,
        serverUrl = { (sessionState.value as? SessionState.SignedIn)?.credentials?.serverUrl },
        auth = { client()?.authParams() },
        ownOnly = ownOnly,
    )

    private fun statsRepository(api: dev.dickey.stereo.stats.StatsApi, file: String) =
        dev.dickey.stereo.stats.StatsRepository(api, File(context.filesDir, file), account = { accountKey() }, switchOffered = statsPrefs::setSwitchOffered)

    private val statsAll by lazy { statsRepository(statsApi, dev.dickey.stereo.stats.StatsRepository.FILE_NAME) }
    private val statsOwn by lazy { statsRepository(statsApi(ownOnly = true), dev.dickey.stereo.stats.StatsRepository.OWN_FILE_NAME) }

    /** The offline bundle cache and the live fetches behind it, as "Include Spotify history" is set right now. Screens use `currentStats()`. */
    val stats: dev.dickey.stereo.stats.StatsRepository get() = if (statsPrefs.spotify.value.ownOnly(accountKey())) statsOwn else statsAll

    /** The range the Stats page shows and the Spotify setting, remembered per device. */
    val statsPrefs: dev.dickey.stereo.stats.StatsPrefs by lazy { dev.dickey.stereo.stats.StatsPrefs(context.getSharedPreferences("stats", Context.MODE_PRIVATE)) }

    /** Radio station: prefs (own DataStore), API client, and the live session. */
    val radioPrefs: RadioPrefs by lazy {
        RadioPrefs(PreferenceDataStoreFactory.create { File(context.filesDir, "datastore/radio.preferences_pb") })
    }

    /** "Notify when requests are ready" and the alert clock (plain SharedPreferences: the worker reads it off the main thread too). */
    val requestsPrefs: dev.dickey.stereo.radio.RequestsPrefs by lazy {
        dev.dickey.stereo.radio.RequestsPrefs(context.getSharedPreferences("requests", Context.MODE_PRIVATE))
    }

    /** A "Ready" notification asked for this album (Navidrome id); [OpenAlbum.play] also starts it. MainShell navigates, then clears it. */
    data class OpenAlbum(val id: String, val play: Boolean)
    val openAlbum = kotlinx.coroutines.flow.MutableStateFlow<OpenAlbum?>(null)

    /** MBIDs (artists and albums) requested this session, so Search and the artist page show "Requested" before the server list catches up. */
    val requestedMbids = kotlinx.coroutines.flow.MutableStateFlow<Set<String>>(emptySet())

    /** "AI playlist endpoint" setting; the custom API key is sealed with the Keystore. */
    val aiPlaylistPrefs: dev.dickey.stereo.radio.AiPlaylistPrefs by lazy {
        dev.dickey.stereo.radio.AiPlaylistPrefs(
            PreferenceDataStoreFactory.create { File(context.filesDir, "datastore/ai_playlist.preferences_pb") },
            dev.dickey.stereo.data.KeystoreCipher("stereo_ai_playlist_key"),
        )
    }

    /** Cached radio backend URL; [RadioApi] needs it synchronously, so it is refreshed from prefs in [scope]. */
    @Volatile private var radioBaseUrl: String = RadioPrefs.DEFAULT_URL

    val radioApi: RadioApi by lazy {
        scope.launch { radioBaseUrl = radioPrefs.stationUrl() }
        RadioApi(http, baseUrl = { radioBaseUrl }, auth = { client()?.authParams() })
    }

    /** The server's cleaned genres (Library genre list, map and pages); cached on disk per radio server and account. */
    val genres: dev.dickey.stereo.data.GenreRepository by lazy {
        dev.dickey.stereo.data.GenreRepository(radioApi, File(context.filesDir, "genres-clean.json"), key = { "$radioBaseUrl|${accountKey()}" },
            prepare = { radioBaseUrl = radioPrefs.stationUrl() })
    }

    private val albumsLock = kotlinx.coroutines.sync.Mutex()
    @Volatile private var albumsCache: Pair<String, List<dev.dickey.stereo.api.Album>>? = null

    /** Every album of the library, fetched once per account and kept for the session (the Genre map and genre pages read it). */
    suspend fun allAlbums(): List<dev.dickey.stereo.api.Album> = albumsLock.withLock {
        val k = accountKey()
        albumsCache?.takeIf { it.first == k }?.let { return@withLock it.second }
        val list = (awaitClient() ?: error("Not signed in")).getAllAlbums()
        albumsCache = k to list
        list
    }

    val radio: RadioSession by lazy {
        RadioSession(radioApi, radioPrefs, playback, client = { client() }, account = { accountKey() }, scope = uiScope)
    }

    /** Change the radio backend; refreshes the cached URL right away so in-flight sessions follow. */
    suspend fun setRadioStationUrl(url: String?) {
        radioPrefs.setStationUrl(url)
        radioBaseUrl = radioPrefs.stationUrl()
    }

    /** In-app updater. Disabled in debug builds: a release APK would install beside them, not over them. */
    private val updatePrefs by lazy { DataStoreUpdatePrefs(updateDataStore) }

    val updates: UpdateManager by lazy {
        UpdateManager(
            source = if (BuildConfig.UPDATER_URL.isNotEmpty()) {
                GitHubUpdateSource(http, baseUrl = BuildConfig.UPDATER_URL, requireHttps = false)
            } else GitHubUpdateSource(http),
            prefs = updatePrefs,
            installer = PackageInstallerApkInstaller(context),
            currentVersion = BuildConfig.VERSION_NAME,
            cacheDir = context.cacheDir,
            scope = scope,
            enabled = !BuildConfig.DEBUG || BuildConfig.UPDATER_URL.isNotEmpty(),
        )
    }
}
