package dev.dickey.stereo.data

import dev.dickey.stereo.api.Genre
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/**
 * The stereo-radio server's genre cleanup (`/v1/genres/...`) as the app uses it. Mirrors Linux's `genre_clean.rs`.
 *
 * The server maps every raw library tag to canonical genres ("Hip-Hop", "Rap" and "hip hop" are all `hip hop`), puts each
 * canonical genre in a family and a parent tree, categorises every album, and sends the similarity edges for the genre map.
 * A [GenreStore] holds the last good answers (kept on disk, so the Library is cleaned before the first request returns) and
 * merges the albums incrementally (`since=version`). Without one (server unreachable, or `ready:false` because it has not
 * seen a credentialed request yet) the app keeps its old behaviour: raw tags plus the generated [GenreKnowledge]. Whether an
 * album's genres came from its artist is internal (`a`); the UI never shows it.
 */
object GenreClean {
    /** How often the Library re-checks the server (seconds). */
    const val REFRESH_SECS = 600L
    /** A full album fetch instead of an increment, now and then, so a missed `removed` cannot linger (seconds). */
    const val FULL_EVERY_SECS = 7L * 24 * 3600
    /** Page size for `/v1/genres/albums`. */
    const val PAGE = 2000

    val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    /** One row of the genre list: a canonical genre, or a raw tag the server could not place ([raw]). */
    data class Entry(val key: String, val label: String, val family: String, val albums: Int, val songs: Int, val tags: List<String>, val raw: Boolean)

    sealed interface Refresh {
        /** Same version as the cache. */
        data object Unchanged : Refresh
        /** A new store (its version differs). */
        data class Updated(val store: GenreStore) : Refresh
        /** The server has no genres yet: keep what is cached. */
        data object NotReady : Refresh
    }

    /** What the genre list shows: the cleaned genres when the store is ready, otherwise the raw tags untouched. Biggest first. */
    fun viewList(store: GenreStore?, raw: List<Genre>): List<Genre> {
        val l = if (store != null && store.ready) store.list(raw).map { Genre(value = it.label, songCount = it.songs, albumCount = it.albums) } else raw
        return l.sortedWith(compareByDescending<Genre> { it.songCount }.thenBy { it.value })
    }

    /**
     * Fetch what changed since [old]. Cleans first (cheap), then the graph and the albums (since the cached albums'
     * version, or everything when there is none or the last full fetch is old). [fetch] returns the JSON of a GET.
     */
    suspend fun refresh(fetch: suspend (path: String, query: List<Pair<String, String>>) -> JsonObject, old: GenreStore?, key: String, now: Long): Refresh {
        var s = old ?: GenreStore(key = key)
        val was = s.version
        s = s.withClean(fetch("/v1/genres/clean", emptyList())) ?: return Refresh.NotReady
        if (old != null && kotlin.math.abs(s.version - was) < 1e-9 && s.albumsVersion > 0.0) return Refresh.Unchanged
        runCatching { fetch("/v1/genres/graph", emptyList()) }.getOrNull()?.let { g -> s = s.withGraph(g) ?: s }
        val full = old == null || s.albumsVersion <= 0.0 || now - s.fullAt > FULL_EVERY_SECS
        val since = if (full) null else s.albumsVersion
        var offset = 0
        var first = true
        while (true) {
            val q = buildList {
                add("limit" to PAGE.toString()); add("offset" to offset.toString())
                since?.let { add("since" to java.math.BigDecimal(it).toPlainString()) }
            }
            val page = fetch("/v1/genres/albums", q)
            s = s.withAlbums(page, first && full) ?: return Refresh.NotReady
            first = false
            val next = page["next"]?.jsonPrimitive?.doubleOrNull?.toInt()
            if (next != null && next > offset) offset = next else break
        }
        return Refresh.Updated(s.copy(key = key, fullAt = if (full) now else s.fullAt))
    }

    fun encode(s: GenreStore): String = json.encodeToString(GenreStore.serializer(), s)

    /** The cached store, if it is for [key] and usable. */
    fun decode(text: String, key: String): GenreStore? =
        runCatching { json.decodeFromString(GenreStore.serializer(), text) }.getOrNull()?.takeIf { it.key == key && it.ready }
}

@Serializable
data class CleanCanon(
    val label: String,
    val family: String,
    val parents: List<String> = emptyList(),
    val ancestors: List<String> = emptyList(),
    val albums: Int = 0,
    val songs: Int = 0,
)

@Serializable
data class CleanRaw(val to: List<String> = emptyList(), val stage: String = "")

@Serializable
data class AlbumCats(val g: List<String>, /** Some genres came from the artist. Internal only. */ val a: Boolean = false)

@Serializable
data class GraphEdge(val a: Int, val b: Int, val w: Double)

@Serializable
data class GenreStore(
    /** Radio server + account: a cache from another one is never read. */
    val key: String = "",
    /** `version` of `/clean`; the cache is keyed by it. */
    val version: Double = 0.0,
    val raw: Map<String, CleanRaw> = emptyMap(),
    val canon: Map<String, CleanCanon> = emptyMap(),
    val graphVersion: Double = 0.0,
    val graphNodes: List<String> = emptyList(),
    val graphEdges: List<GraphEdge> = emptyList(),
    val albumsVersion: Double = 0.0,
    val albums: Map<String, AlbumCats> = emptyMap(),
    /** Unix seconds of the last full album fetch. */
    val fullAt: Long = 0,
) {
    private val rawCi: Map<String, String> by lazy { raw.keys.associateBy { it.trim().lowercase() } }

    /** Usable for the Library: the server has built its genres. */
    val ready: Boolean get() = canon.isNotEmpty() && version > 0.0

    /** The map can use the server's graph. */
    val graphReady: Boolean get() = ready && graphNodes.isNotEmpty()

    private fun JsonElement?.strings(): List<String> = (this as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull } ?: emptyList()
    private fun JsonElement?.num(): Double = (this as? JsonPrimitive)?.doubleOrNull ?: 0.0
    private fun lc(s: String) = s.trim().lowercase()

    /** Read a `/clean` answer; null when it is not ready. */
    fun withClean(v: JsonObject): GenreStore? {
        if ((v["ready"] as? JsonPrimitive)?.booleanOrNull != true) return null
        val raw = (v["raw"] as? JsonObject)?.mapValues { (_, r) ->
            val o = r as? JsonObject
            CleanRaw(o?.get("to").strings().map(::lc), (o?.get("stage") as? JsonPrimitive)?.contentOrNull.orEmpty())
        } ?: emptyMap()
        val canon = HashMap<String, CleanCanon>()
        (v["canonical"] as? JsonObject)?.forEach { (k, c) ->
            val o = c as? JsonObject ?: return@forEach
            canon[lc(k)] = CleanCanon(
                label = (o["label"] as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotEmpty() } ?: k,
                family = (o["family"] as? JsonPrimitive)?.contentOrNull ?: GenreMap.OTHER,
                parents = o["parents"].strings().map(::lc), ancestors = o["ancestors"].strings().map(::lc),
                albums = o["albums"].num().toInt(), songs = o["songs"].num().toInt(),
            )
        }
        return copy(raw = raw, canon = canon, version = v["version"].num())
    }

    /** Read a `/graph` answer (node ids index the edges); null when there is nothing to use. */
    fun withGraph(v: JsonObject): GenreStore? {
        val nodes = (v["nodes"] as? JsonArray)?.mapNotNull { ((it as? JsonObject)?.get("id") as? JsonPrimitive)?.contentOrNull?.let(::lc) } ?: emptyList()
        if (nodes.isEmpty() || (v["ready"] as? JsonPrimitive)?.booleanOrNull == false) return null
        val at = nodes.withIndex().associate { it.value to it.index }
        val edges = (v["edges"] as? JsonArray)?.mapNotNull { e ->
            val a = e as? JsonArray ?: return@mapNotNull null
            val x = at[lc((a.getOrNull(0) as? JsonPrimitive)?.contentOrNull ?: return@mapNotNull null)] ?: return@mapNotNull null
            val y = at[lc((a.getOrNull(1) as? JsonPrimitive)?.contentOrNull ?: return@mapNotNull null)] ?: return@mapNotNull null
            val w = (a.getOrNull(2) as? JsonPrimitive)?.doubleOrNull ?: return@mapNotNull null
            GraphEdge(x, y, w)
        } ?: emptyList()
        return copy(graphNodes = nodes, graphEdges = edges, graphVersion = v["version"].num())
    }

    /**
     * Merge an `/albums` page: a full answer replaces the table ([first] = the first page of it), an increment upserts and
     * drops `removed`. Null when the answer is not ready.
     */
    fun withAlbums(v: JsonObject, first: Boolean): GenreStore? {
        if ((v["ready"] as? JsonPrimitive)?.booleanOrNull != true) return null
        val full = (v["full"] as? JsonPrimitive)?.booleanOrNull == true
        val table = if (full && first) HashMap() else HashMap(albums)
        (v["albums"] as? JsonObject)?.forEach { (id, a) ->
            val o = a as? JsonObject ?: return@forEach
            table[id] = AlbumCats(o["g"].strings().map(::lc), o["a"].num() > 0)
        }
        v["removed"].strings().forEach { table.remove(it) }
        return copy(albums = table, albumsVersion = v["version"].num())
    }

    private fun rawEntry(tag: String): CleanRaw? = raw[tag] ?: rawCi[lc(tag)]?.let { raw[it] }

    /** The canonical genres a raw tag was mapped to (exact tag first, then ignoring case). Empty = junk or unplaced. */
    fun canonOfRaw(tag: String): List<String> = rawEntry(tag)?.to?.filter { it in canon } ?: emptyList()

    private fun serverJunk(tag: String) = rawEntry(tag)?.stage.let { it == "junk" || it == "llm_junk" }

    /**
     * The Library's genre list: the server's canonical genres that have albums, with the raw tags that map to each (from
     * [rawGenres], the library's `getGenres`), plus the raw tags the server has not placed. Biggest first.
     */
    fun list(rawGenres: List<Genre>): List<GenreClean.Entry> {
        val tags = HashMap<String, MutableList<Pair<String, Int>>>()
        val loose = ArrayList<GenreClean.Entry>()
        for (g in rawGenres) {
            val name = g.value.trim()
            if (name.isEmpty()) continue
            val to = canonOfRaw(name)
            if (to.isNotEmpty()) to.forEach { tags.getOrPut(it) { ArrayList() }.add(name to g.songCount) }
            else if (!serverJunk(name) && !GenreMap.isJunk(name)) loose += GenreClean.Entry(name, name, GenreMap.OTHER, g.albumCount, g.songCount, listOf(name), true)
        }
        val out = canon.filter { it.value.albums > 0 }.map { (k, c) ->
            val t = (tags[k] ?: emptyList<Pair<String, Int>>()).sortedWith(compareByDescending<Pair<String, Int>> { it.second }.thenBy { it.first })
            GenreClean.Entry(k, c.label, c.family, c.albums, c.songs, t.map { it.first }, false)
        }.toMutableList()
        // an unplaced raw tag that spells a canonical label is that genre, not a second entry
        val have = out.map { lc(it.label) }.toHashSet()
        out += loose.filter { lc(it.label) !in have }
        return out.sortedWith(compareByDescending<GenreClean.Entry> { it.songs }.thenBy { it.label })
    }

    /** The canonical key a genre name stands for: a canonical key or label, or a raw tag the server mapped. */
    fun resolve(name: String): String? {
        val k = lc(name)
        if (k in canon) return k
        canon.entries.firstOrNull { lc(it.value.label) == k }?.let { return it.key }
        return canonOfRaw(name).firstOrNull()
    }

    /** [key] and every genre below it in the tree. */
    fun withDescendants(key: String): Set<String> = canon.filter { key in it.value.ancestors }.keys + key

    /** Album ids in genre [key]; with [sub], also those of its subgenres. An album in several of them counts once. */
    fun albumIds(key: String, sub: Boolean): List<String> {
        val set = if (sub) withDescendants(key) else setOf(key)
        return albums.filter { (_, a) -> a.g.any { it in set } }.keys.sorted()
    }

    /** The raw tags to ask Subsonic for songs of canonical genre [key] (and its subgenres with [sub]). */
    fun rawTags(key: String, sub: Boolean): List<String> {
        val set = if (sub) withDescendants(key) else setOf(key)
        return raw.filter { (_, r) -> r.to.any { it in set } }.keys.sorted()
    }

    /** The map's input: canonical genres with albums, and the server's edges between them. */
    fun mapInput(): Pair<List<GenreMap.CleanGenre>, List<Triple<Int, Int, Double>>> {
        val genres = ArrayList<GenreMap.CleanGenre>()
        val remap = IntArray(graphNodes.size) { -1 }
        graphNodes.forEachIndexed { i, id ->
            val c = canon[id] ?: return@forEachIndexed
            if (c.albums == 0) return@forEachIndexed
            remap[i] = genres.size
            genres += GenreMap.CleanGenre(c.label, c.family, c.songs, c.albums)
        }
        val edges = graphEdges.mapNotNull { e ->
            val x = remap.getOrNull(e.a) ?: -1
            val y = remap.getOrNull(e.b) ?: -1
            if (x >= 0 && y >= 0) Triple(x, y, e.w) else null
        }
        return genres to edges
    }
}
