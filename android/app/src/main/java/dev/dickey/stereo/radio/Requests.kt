package dev.dickey.stereo.radio

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// Requests: shared contract in docs/design.md ("Requests (shared)"). Field names match stereo-radio `/v1/requests/*`.

/** An artist found by `GET /v1/requests/search` or opened from it. [state] is "library", "requested" or "none". */
@Serializable
data class ReqArtist(
    val mbid: String = "",
    val name: String = "",
    val disambiguation: String? = null,
    val type: String? = null,
    val country: String? = null,
    val area: String? = null,
    val since: String? = null,
    val genres: List<String> = emptyList(),
    val hint: String? = null,
    val imageUrl: String? = null,
    val inLidarr: Boolean = false,
    val state: String = "none",
)

/** An album: a search hit (with [artist]) or a row of an artist page ([type] Album, EP or Single). */
@Serializable
data class ReqAlbum(
    val mbid: String = "",
    val title: String = "",
    val artist: String? = null,
    val artistMbid: String? = null,
    val type: String? = null,
    val year: Int? = null,
    val coverUrl: String? = null,
    val state: String = "none",
)

@Serializable
data class ReqSearchResponse(
    val artists: List<ReqArtist> = emptyList(),
    val albums: List<ReqAlbum> = emptyList(),
    val lidarrOk: Boolean = true,
    val message: String? = null,
)

/** `GET /v1/requests/artist/{mbid}`: the artist plus overview and discography, newest first. */
@Serializable
data class ReqArtistPage(
    val mbid: String = "",
    val name: String = "",
    val hint: String? = null,
    val type: String? = null,
    val imageUrl: String? = null,
    val overview: String? = null,
    val message: String? = null,
    val state: String = "none",
    val albums: List<ReqAlbum> = emptyList(),
)

@Serializable data class ReqFolder(val path: String = "", val name: String = "")
@Serializable data class ReqProfile(val id: Int = 0, val name: String = "")
@Serializable data class ReqDefaults(val rootFolderPath: String? = null, val qualityProfileId: Int? = null, val metadataProfileId: Int? = null)

@Serializable
data class ReqOptions(
    val rootFolders: List<ReqFolder> = emptyList(),
    val qualityProfiles: List<ReqProfile> = emptyList(),
    val metadataProfiles: List<ReqProfile> = emptyList(),
    val defaults: ReqDefaults = ReqDefaults(),
)

/** Choices from "More options"; null fields mean "Lidarr's default". */
data class ReqChoice(val rootFolderPath: String? = null, val qualityProfileId: Int? = null, val metadataProfileId: Int? = null) {
    val isDefault: Boolean get() = rootFolderPath == null && qualityProfileId == null && metadataProfileId == null
}

@Serializable
data class ReqAlbumStatus(
    val mbid: String = "",
    val title: String = "",
    val status: String = "searching",
    val progress: Int? = null,
    val navidromeId: String? = null,
    val readyAt: Long? = null,
)

/** One row of `GET /v1/requests`. [kind] is "artist" or "album". */
@Serializable
data class ReqItem(
    val id: String = "",
    val kind: String = "album",
    val mbid: String = "",
    val name: String = "",
    val artist: String? = null,
    val artistMbid: String? = null,
    val monitor: String? = null,
    val status: String = "searching",
    val statusText: String = "",
    val progress: Int? = null,
    val canRetry: Boolean = false,
    val requestedAt: Long = 0,
    val readyAt: Long? = null,
    val coverUrl: String? = null,
    val albumId: String? = null,
    val albums: List<ReqAlbumStatus> = emptyList(),
    val albumCount: Int = 0,
    val readyCount: Int = 0,
) {
    /** The Navidrome album to open: [albumId], else the first ready album's id (artist requests). */
    val openAlbumId: String? get() = albumId?.takeIf { it.isNotBlank() } ?: albums.firstOrNull { !it.navidromeId.isNullOrBlank() && it.status == "ready" }?.navidromeId
}

@Serializable
data class ReqList(
    val now: Long = 0,
    val lidarrOk: Boolean = true,
    val message: String? = null,
    val items: List<ReqItem> = emptyList(),
)

/** `{ids, created, already, lidarr}` from the two POSTs. */
@Serializable
data class ReqAddResult(val ids: List<String> = emptyList(), val created: Boolean = true, val already: Boolean = false, val lidarr: String? = null)

/** The three filter chips of the Requests screen. */
enum class ReqTab(val label: String) { ACTIVE("Active"), READY("Ready"), PROBLEMS("Problems") }

/** How the add sheet asks for music. */
enum class ReqMonitor(val wire: String, val title: String) {
    ALL("all", "All albums"),
    NEW("new", "Only new releases"),
    ALBUM("album", "Just this album"),
    PICK("pick", "Pick albums"),
}

/** One notification to post: an album that became playable. */
data class ReadyAlert(val albumTitle: String, val artist: String, val navidromeId: String, val readyAt: Long)

/** What the "Not in your library" section of Search shows. */
sealed interface ReqSearchUi {
    /** Nothing to show: query too short, Lidarr not set up (503), or nothing found. */
    data object Hidden : ReqSearchUi
    data object Searching : ReqSearchUi
    data class Results(val artists: List<ReqArtist>, val albums: List<ReqAlbum>, val message: String?) : ReqSearchUi
    data class Failed(val message: String) : ReqSearchUi
}

object Requests {
    private val json = Json { ignoreUnknownKeys = true; coerceInputValues = true }

    const val SECTION = "Not in your library"
    const val FOOTNOTE = "Results from MusicBrainz via Lidarr."
    const val SEARCH_ERROR = "Couldn't reach Lidarr right now. Your library results are still shown."
    const val EMPTY = "Nothing requested yet. Search for an artist and tap + to add it."
    const val FOOTER = "Not found items are retried by Lidarr on its own; Retry searches again now."
    const val HOME_SUBTITLE = "What you asked for, and where it is"
    const val LOAD_ERROR = "Couldn't load Requests"
    const val SEND_ERROR = "Couldn't send the request"
    const val SETTING = "Notify when requests are ready"
    const val SETTING_SUMMARY = "A notification when something you asked for can be played."
    const val MIN_CHARS = 2
    const val DEBOUNCE_MS = 400L
    const val REFRESH_MS = 10_000L

    fun parseSearch(text: String): ReqSearchResponse = json.decodeFromString(ReqSearchResponse.serializer(), text)
    fun parseArtist(text: String): ReqArtistPage = json.decodeFromString(ReqArtistPage.serializer(), text)
    fun parseOptions(text: String): ReqOptions = json.decodeFromString(ReqOptions.serializer(), text)
    fun parseList(text: String): ReqList = json.decodeFromString(ReqList.serializer(), text)
    fun parseAdd(text: String): ReqAddResult = json.decodeFromString(ReqAddResult.serializer(), text)

    /** The apps drop results the library already has; the library section above shows them. */
    fun visible(r: ReqSearchResponse): ReqSearchResponse =
        r.copy(artists = r.artists.filter { it.state != "library" }, albums = r.albums.filter { it.state != "library" })

    fun isEmpty(r: ReqSearchResponse) = r.artists.isEmpty() && r.albums.isEmpty()

    /** "Artist · <hint>" under an artist result; falls back to the type. */
    fun artistLine(a: ReqArtist): String = listOfNotNull(a.hint?.takeIf { it.isNotBlank() } ?: a.type?.takeIf { it.isNotBlank() }).joinToString(" · ")

    /** "Album · <artist> · <year>" for an album result. */
    fun albumLine(a: ReqAlbum): String = listOfNotNull(a.type?.takeIf { it.isNotBlank() } ?: "Album", a.artist?.takeIf { it.isNotBlank() }, a.year?.toString()).joinToString(" · ")

    /** The artist page's sections, in order; one with no items is absent. */
    fun sections(albums: List<ReqAlbum>): List<Pair<String, List<ReqAlbum>>> = listOf(
        "Albums" to albums.filter { it.type.isNullOrBlank() || it.type.equals("Album", true) || (!it.type.equals("EP", true) && !it.type.equals("Single", true)) },
        "EPs" to albums.filter { it.type.equals("EP", true) },
        "Singles" to albums.filter { it.type.equals("Single", true) },
    ).filter { it.second.isNotEmpty() }

    /** Which pill a result or discography row shows: "In library", "Requested", or null (a + button). */
    fun pill(state: String): String? = when (state) { "library" -> "In library"; "requested" -> "Requested"; else -> null }

    /** Ids of albums that can still be picked (not in the library, not already requested). */
    fun pickable(albums: List<ReqAlbum>): List<ReqAlbum> = albums.filter { it.state == "none" }

    /** The add sheet's options, in order; "Just this album" only when opened from an album. */
    fun monitorOptions(fromAlbum: Boolean): List<ReqMonitor> =
        if (fromAlbum) ReqMonitor.entries else ReqMonitor.entries.filter { it != ReqMonitor.ALBUM }

    fun monitorDefault(fromAlbum: Boolean) = if (fromAlbum) ReqMonitor.ALBUM else ReqMonitor.ALL

    fun monitorSubtitle(m: ReqMonitor, albumTitle: String?): String = when (m) {
        ReqMonitor.ALL -> "Everything they have released"
        ReqMonitor.NEW -> "Nothing old, grab future albums"
        ReqMonitor.ALBUM -> "${albumTitle.orEmpty()} only"
        ReqMonitor.PICK -> "Choose from the list"
    }

    fun addButton(m: ReqMonitor) = if (m == ReqMonitor.NEW) "Add" else "Add and search"

    /** The sheet's Add button is off while Pick albums has nothing ticked. */
    fun canAdd(m: ReqMonitor, picked: Int) = m != ReqMonitor.PICK || picked > 0

    private fun optionsJson(c: ReqChoice?): JsonObject? =
        if (c == null || c.isDefault) null else buildJsonObject {
            c.rootFolderPath?.let { put("rootFolderPath", JsonPrimitive(it)) }
            c.qualityProfileId?.let { put("qualityProfileId", JsonPrimitive(it)) }
            c.metadataProfileId?.let { put("metadataProfileId", JsonPrimitive(it)) }
        }

    /**
     * Body of `POST /v1/requests/artist`. [pick] is the albums ticked (Pick albums) or the single album (Just this album).
     * Only-new and all-albums send no album list.
     */
    fun artistBody(mbid: String, name: String, monitor: ReqMonitor, pick: List<ReqAlbum>, choice: ReqChoice? = null): JsonObject = buildJsonObject {
        put("mbid", JsonPrimitive(mbid))
        put("name", JsonPrimitive(name))
        put("monitor", JsonPrimitive(monitor.wire))
        put("albums", buildJsonArray {
            if (monitor == ReqMonitor.ALBUM || monitor == ReqMonitor.PICK) pick.forEach {
                add(buildJsonObject { put("mbid", JsonPrimitive(it.mbid)); put("title", JsonPrimitive(it.title)) })
            }
        })
        optionsJson(choice)?.let { put("options", it) }
    }

    /** Body of `POST /v1/requests/album` (a search hit or a "+" on an artist page's row). */
    fun albumBody(album: ReqAlbum, artistName: String?, artistMbid: String?, choice: ReqChoice? = null): JsonObject = buildJsonObject {
        put("mbid", JsonPrimitive(album.mbid))
        put("title", JsonPrimitive(album.title))
        put("artist", JsonPrimitive(artistName ?: album.artist.orEmpty()))
        (artistMbid ?: album.artistMbid)?.takeIf { it.isNotBlank() }?.let { put("artistMbid", JsonPrimitive(it)) }
        optionsJson(choice)?.let { put("options", it) }
    }

    /** Toast text for a failed request. */
    fun sendError(e: Throwable): String = when {
        e is RadioHttpException && e.code == 503 -> "Lidarr isn't set up on the server"
        e is RadioHttpException && e.code == 502 -> "Lidarr couldn't take that request"
        else -> SEND_ERROR
    }

    fun requestedToast(name: String) = "Requested: $name"

    /** True when the server says Lidarr is not set up (so every entry point hides). */
    fun notConfigured(e: Throwable) = e is RadioHttpException && e.code == 503

    // ---- Requests list ----

    fun tabOf(status: String): ReqTab = when (status) {
        "ready" -> ReqTab.READY
        "notfound", "failed" -> ReqTab.PROBLEMS
        else -> ReqTab.ACTIVE // searching, downloading, importing, watching, and anything new
    }

    fun isActive(item: ReqItem) = tabOf(item.status) == ReqTab.ACTIVE

    fun activeCount(items: List<ReqItem>) = items.count(::isActive)

    /** Items on a chip, newest first. */
    fun filter(items: List<ReqItem>, tab: ReqTab): List<ReqItem> =
        items.filter { tabOf(it.status) == tab }.sortedByDescending { it.requestedAt }

    /** The chip to open on: Active when anything is active, else the first non-empty one. */
    fun defaultTab(items: List<ReqItem>): ReqTab =
        if (items.any(::isActive)) ReqTab.ACTIVE else ReqTab.entries.firstOrNull { t -> items.any { tabOf(it.status) == t } } ?: ReqTab.ACTIVE

    fun counts(items: List<ReqItem>): Map<ReqTab, Int> = ReqTab.entries.associateWith { t -> items.count { tabOf(it.status) == t } }

    /** Whether the list should refresh by itself (every [REFRESH_MS]). */
    fun shouldAutoRefresh(items: List<ReqItem>) = items.any(::isActive)

    /** Progress bar fraction 0..1, only while downloading. */
    fun progressFraction(item: ReqItem): Float? =
        if (item.status == "downloading") item.progress?.coerceIn(0, 100)?.let { it / 100f } else null

    /** Subtitle under a request's name: the artist for an album, "N of M ready" for an artist with several albums. */
    fun rowSubtitle(item: ReqItem): String? = when {
        item.kind == "album" -> item.artist?.takeIf { it.isNotBlank() }
        item.albumCount > 1 -> "${item.readyCount} of ${item.albumCount} albums ready"
        else -> null
    }

    /** Dropping a dismissed row without waiting for the server. */
    fun withoutItem(items: List<ReqItem>, id: String) = items.filterNot { it.id == id }

    // ---- Alerts ----

    /**
     * Albums that became playable since [lastAlertAt]: ready, with a Navidrome id, `readyAt` later than it.
     * Null [lastAlertAt] (the first poll) selects nothing; the caller only records `now`. Oldest first.
     */
    fun alerts(items: List<ReqItem>, lastAlertAt: Long?): List<ReadyAlert> {
        if (lastAlertAt == null) return emptyList()
        val out = ArrayList<ReadyAlert>()
        for (it in items) {
            if (it.kind == "artist" && it.albums.isNotEmpty()) {
                for (a in it.albums) {
                    val at = a.readyAt ?: continue
                    val id = a.navidromeId?.takeIf { s -> s.isNotBlank() } ?: continue
                    if (a.status == "ready" && at > lastAlertAt) out += ReadyAlert(a.title, it.artist?.takeIf { s -> s.isNotBlank() } ?: it.name, id, at)
                }
            } else {
                val at = it.readyAt ?: continue
                val id = it.openAlbumId ?: continue
                if (it.status == "ready" && at > lastAlertAt) out += ReadyAlert(it.name, it.artist?.takeIf { s -> s.isNotBlank() } ?: it.name, id, at)
            }
        }
        return out.sortedBy { it.readyAt }.distinctBy { it.navidromeId }
    }

    fun alertTitle(a: ReadyAlert) = "Ready: ${a.albumTitle}"
    fun alertText(a: ReadyAlert) = "${a.artist} is in your library."

    /** The value to store as `lastAlertAt` after a poll: the server clock, never going backwards. */
    fun nextLastAlert(previous: Long?, now: Long): Long = if (previous == null) now else maxOf(previous, now)

    // ---- Search flow ----

    /**
     * Debounced (400 ms) request search: under 2 characters nothing is asked and the section hides; an answer for an
     * older query is dropped (flatMapLatest). A 503 hides the section; any other failure is [ReqSearchUi.Failed].
     */
    @OptIn(FlowPreview::class, ExperimentalCoroutinesApi::class)
    fun searchFlow(
        queries: Flow<String>,
        debounceMs: Long = DEBOUNCE_MS,
        search: suspend (String) -> ReqSearchResponse,
    ): Flow<ReqSearchUi> =
        queries.map { it.trim() }
            .debounce(debounceMs)
            .distinctUntilChanged()
            .flatMapLatest { q ->
                if (q.length < MIN_CHARS) flow { emit(ReqSearchUi.Hidden) }
                else flow {
                    emit(ReqSearchUi.Searching)
                    try {
                        val r = visible(search(q))
                        emit(if (isEmpty(r)) ReqSearchUi.Hidden else ReqSearchUi.Results(r.artists, r.albums, r.message?.takeIf { it.isNotBlank() }))
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        emit(if (notConfigured(e)) ReqSearchUi.Hidden else ReqSearchUi.Failed(SEARCH_ERROR))
                    }
                }
            }
}

/** Result of one alert poll. */
data class PollOutcome(val posted: List<ReadyAlert>, val recordedAt: Long)

/**
 * One alert poll: fetch the list, post a notification for each album ready since the stored `lastAlertAt`, then store the
 * server's `now`. The first poll (nothing stored) only records it. A failed fetch throws before anything is stored, so
 * the next poll still sees the same albums.
 */
suspend fun pollRequestAlerts(
    fetch: suspend () -> ReqList,
    load: () -> Long?,
    save: (Long) -> Unit,
    post: (ReadyAlert) -> Unit,
): PollOutcome {
    val list = fetch()
    val last = load()
    val alerts = Requests.alerts(list.items, last)
    alerts.forEach(post)
    val next = Requests.nextLastAlert(last, list.now)
    save(next)
    return PollOutcome(alerts, next)
}
