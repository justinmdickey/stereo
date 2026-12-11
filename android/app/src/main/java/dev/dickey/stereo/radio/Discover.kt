package dev.dickey.stereo.radio

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// Discover: shared contract in docs/design.md ("Discover (shared)"). Field names match the server exactly.

/** One suggestion. [kind] is "artist", "album" or "song"; every other field except [name] may be null. */
@Serializable
data class DiscoverItem(
    val kind: String = "artist",
    val name: String = "",
    val artist: String? = null,
    val mbid: String? = null,
    val year: Int? = null,
    val reason: String? = null,
    val coverUrl: String? = null,
    val listenUrl: String? = null,
    /** An artist's photo (Wikimedia Commons, or a Cover Art Archive cover); null = the letter circle. Added 12-08. */
    val imageUrl: String? = null,
    val requested: Boolean = false,
) {
    /** Stable identity inside a response (an item can sit on two shelves; both are the same request). */
    val key: String get() = "$kind:${mbid ?: name}"

    /** An artist's "Because you like X" line, written small and grey under the name; other reasons live in the shelf header. */
    val because: String?
        get() = reason?.trim()?.takeIf { kind == "artist" && it.startsWith(Discover.BECAUSE) }

    /** Second line of a card: "Artist · 2019" for albums, nothing for artists and songs. */
    val subtitle: String?
        get() = if (kind != "album") null else listOfNotNull(artist?.takeIf { it.isNotBlank() }, year?.toString())
            .joinToString(" · ").ifEmpty { null }
}

@Serializable
data class DiscoverShelf(val id: String = "", val title: String = "", val kind: String = "", val items: List<DiscoverItem> = emptyList()) {
    /**
     * The shelf's one-line reason, said once under its title instead of on every tile. Items that agree share it;
     * ", by Artist" is cut off; "New from X" becomes "New from artists you play". Null when the reasons really differ.
     */
    val subtitle: String?
        get() {
            var seen: String? = null
            for (it in items) {
                val r = it.reason?.trim().orEmpty()
                if (r.isEmpty()) continue
                val n = when {
                    r.startsWith(Discover.BECAUSE) -> return null // each tile carries its own
                    ", by " in r -> r.substringBefore(", by ")
                    r.startsWith("New from ") -> "New from artists you play"
                    else -> r
                }
                if (seen == null) seen = n else if (seen != n) return null
            }
            return seen
        }
}

/** `GET /v1/discover` answer. */
@Serializable
data class DiscoverResponse(
    val canRequest: Boolean = false,
    val shelves: List<DiscoverShelf> = emptyList(),
    /** How many items are marked "Not interested". */
    val hiddenCount: Int = 0,
)

/** One entry of `GET /v1/discover/hidden`. */
@Serializable
data class HiddenItem(val kind: String = "artist", val name: String = "", val artist: String? = null, val mbid: String? = null) {
    val key: String get() = "$kind:${mbid ?: name}"
    val line: String get() = if (kind == "album" && !artist.isNullOrBlank()) "Album by $artist" else if (kind == "album") "Album" else "Artist"
}

@Serializable
private data class HiddenList(val items: List<HiddenItem> = emptyList())

/** Where a card's Request button is. */
enum class RequestState { IDLE, REQUESTING, REQUESTED }

object Discover {
    private val json = Json { ignoreUnknownKeys = true; coerceInputValues = true }

    /** Parses the page answer; shelves with no items are dropped (the server never sends them, but be safe). */
    fun parse(text: String): DiscoverResponse {
        val r = json.decodeFromString(DiscoverResponse.serializer(), text)
        return r.copy(shelves = r.shelves.filter { it.items.isNotEmpty() })
    }

    const val BECAUSE = "Because you like"
    const val HIDE_FAILED = "Couldn't hide that"
    const val NOT_INTERESTED = "Not interested"
    const val REFRESHING = "Finding something different..."

    fun parseHidden(text: String): List<HiddenItem> = json.decodeFromString(HiddenList.serializer(), text).items

    /** Body of `POST /v1/discover/hide` and `/unhide`: name and mbid, plus the artist for an album. */
    fun hideBody(kind: String, name: String, artist: String?, mbid: String?): JsonObject = buildJsonObject {
        put("kind", JsonPrimitive(kind))
        put("name", JsonPrimitive(name))
        if (kind == "album" && !artist.isNullOrBlank()) put("artist", JsonPrimitive(artist))
        if (!mbid.isNullOrBlank()) put("mbid", JsonPrimitive(mbid))
    }

    fun hideBody(item: DiscoverItem): JsonObject = hideBody(item.kind, item.name, item.artist, item.mbid)

    /**
     * Takes an item off the page after "Not interested": every copy of it, plus (for an artist) that artist's albums,
     * and drops a shelf that ends up empty.
     */
    fun remove(shelves: List<DiscoverShelf>, item: DiscoverItem): List<DiscoverShelf> =
        shelves.map { s ->
            s.copy(items = s.items.filterNot {
                it.key == item.key || (item.kind == "artist" && it.kind == "album" && it.artist.equals(item.name, ignoreCase = true))
            })
        }.filter { it.items.isNotEmpty() }

    /** Body of `POST /v1/discover/request` (auth goes in the URL query). */
    fun requestBody(item: DiscoverItem): JsonObject = buildJsonObject {
        put("kind", JsonPrimitive(item.kind))
        put("mbid", JsonPrimitive(item.mbid.orEmpty()))
        put("name", JsonPrimitive(item.name))
    }

    /** The Request button exists only when the server can request, the item has an mbid and is not a song. */
    fun showRequest(item: DiscoverItem, canRequest: Boolean): Boolean =
        canRequest && item.kind != "song" && !item.mbid.isNullOrBlank()

    fun initialState(item: DiscoverItem): RequestState = if (item.requested) RequestState.REQUESTED else RequestState.IDLE

    /** Marks every copy of the item (same kind and mbid, on any shelf) as requested. */
    fun markRequested(shelves: List<DiscoverShelf>, key: String): List<DiscoverShelf> =
        shelves.map { s -> s.copy(items = s.items.map { if (it.key == key) it.copy(requested = true) else it }) }

    /** Toast text for a failed request. */
    fun requestError(e: Throwable): String = when {
        e is RadioHttpException && e.code == 503 -> "Lidarr isn't set up on the server"
        e is RadioHttpException && e.code == 502 -> "Lidarr couldn't take that request"
        else -> "Couldn't send the request"
    }

    const val LOAD_ERROR = "Couldn't load Discover"
}
