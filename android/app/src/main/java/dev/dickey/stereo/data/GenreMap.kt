package dev.dickey.stereo.data

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Genre map: a graph of genres built client-side from the library (docs/design.md, "Genre map"). Same algorithm and
 * constants as the Linux app (`genre_map.rs`).
 *
 * Genre tags are first merged when they only differ by case, spaces, hyphens, "&"/"and" or "alt"/"alternative"
 * ([genreKey]); the merged node carries the name of its biggest variant. Every merged genre is a node. Two genres overlap on albums (both tag an album) and on artists (an artist has albums in both);
 * the weight is the Jaccard of the pooled albums + artists. A strong edge needs 2 shared albums or 2 shared artists
 * and [MIN_JACCARD]; each node keeps its [PER_NODE] strongest. A node left without any edge is attached to its best
 * partner by a weak edge (any single shared album or artist). One still alone is then linked by knowledge instead: its
 * name contains another genre's name ("Chicago Blues" -> "Blues") or a built-in parent table ([GenreKnowledge]) names
 * its parent genre (or, if that is not shown, a shown sibling). Tags are first read through the alias table
 * ("Alt. Rock", translations) and junk tags (URLs, "Other", digits) never become nodes. Knowledge edges are weak
 * (faint, a softer spring) and also tie small components to the main graph; genres nothing is known about stay
 * alone. Communities come from deterministic label propagation (they light up as a group); the layout is ONE
 * fixed-iteration Fruchterman-Reingold run from a seeded start (each family in its own sector) with every genre pulled
 * to its family's centroid, normalised to -1..1. Same input, same output.
 *
 * Semantic zoom: every genre belongs to a family ([familyOf]: Rock, Electronic, ... Other; the table's parents walked
 * to a top-level genre, with an override map as the seam for the server's cleaned families). A [Family] is a bubble
 * at the centroid of its members, sized by song count, tied to other families by aggregated [FamEdge]s. Zoomed out
 * ([lodLevel] 0) only the bubbles show; zooming into an area splits the families there into their major genres
 * (level 1, the song threshold [minSize] falls with zoom) and then every genre (level 2). [lodTargets] says what is
 * visible for a zoom and viewport; the view eases towards it ([ease]) so the change is a cross-fade, and places a
 * member between its family's centroid and its own position by how far the family has opened ([drawnPos]).
 */
object GenreMap {
    const val PER_NODE = 3
    const val MIN_JACCARD = 0.04
    const val MIN_SHARED = 2
    private const val ITERATIONS = 300
    /** Weight carried by a knowledge edge (name or parent link). */
    const val KNOW_W = 0.02
    /** Knowledge links added for a node that has no edge at all. */
    private const val KNOW_PER_NODE = 2
    /** Spring strength of a weak edge in the layout (a strong one is 0.4 + w). */
    private const val WEAK_SPRING = 0.22
    const val PALETTE_LEN = 8
    /** Spring strength pulling a genre to its family's centroid in the layout. */
    private const val FAMILY_PULL = 1.2
    /** Extra repulsion between genres of different families, so the clusters keep apart. */
    private const val FAMILY_REPEL = 2.5
    /** Each family keeps its strongest [FAM_PER] links to other families. */
    const val FAM_PER = 3
    /** Zoom at which families start to split into their major genres (level 1) and at which every genre shows (level 2). */
    const val Z_MAJOR = 1.7
    const val Z_ALL = 3.8
    /** Hysteresis: a level is left only once the zoom is this fraction below the zoom that entered it. */
    const val LOD_EXIT = 0.85
    /** Each open family always shows its biggest genres, whatever the threshold. */
    const val ALWAYS_TOP = 2
    /** Per-second rate of the cross-fade easing. */
    private const val EASE_RATE = 9.0
    /** Where a family-zoom ends up: never below Z_MAJOR * FOCUS_MIN (so it opens) nor above Z_ALL * FOCUS_MAX. */
    private const val FOCUS_MIN = 1.25
    private const val FOCUS_MAX = 0.9
    const val OTHER = "Other"
    /** Screen-space radius (dp-scaled px) within which a pointer or tap reveals nearby genre names, at zoom 1. */
    const val PROX_REACH = 120.0

    /** Family colours, by position in [GenreKnowledge.FAMILIES]; the last slot is "Other" (grey). */
    val FAMILY_COLORS: List<Long> = listOf(
        0xFFD9776A, 0xFF6FB6C9, 0xFFE9B949, 0xFFB397DB, 0xFF8B93A8, 0xFFE0558C, 0xFFE08FB0, 0xFF93C47D, 0xFFD6925C, 0xFF5B7FD6, 0xFFC46BD0, 0xFFE3D8A3, 0xFF4FB3A3, 0xFFF0A050, 0xFF7BC043, 0xFFA0845C, 0xFF9AA5B1, 0xFF6B6B6B,
    )

    data class GenreIn(val name: String, val songs: Int, val albums: Int)
    /** One album as the map reads it: its artist id (empty if unknown) and its genre tags. */
    data class AlbumIn(val artist: String, val genres: List<String>)
    /**
     * [color]: community rank ([PALETTE_LEN] = none), the community, which lights up as a group. [fam]: index into [Graph.fams].
     * [rank]: position among its family's members, biggest first (0 = the biggest).
     */
    data class Node(val name: String, val songs: Int, val albums: Int, val x: Double, val y: Double, val size: Double, val color: Int, val fam: Int, val rank: Int)
    /**
     * A family bubble: the genres that start from one top-level genre, at their centroid. [color]: index into
     * [FAMILY_COLORS]. [size]: 0..1, the square root of the song count over the biggest family's. [members]: node indexes,
     * biggest first. [spread]: distance from the centroid to the furthest member.
     */
    data class Family(val name: String, val color: Int, val x: Double, val y: Double, val songs: Int, val albums: Int, val size: Double, val members: List<Int>, val spread: Double)
    /** Aggregated link between two families: [w] is the sum of the weights of the genre edges across them, [n] their count. */
    data class FamEdge(val a: Int, val b: Int, val w: Double, val n: Int)
    /** [weak]: a fallback link below the normal thresholds, drawn fainter. */
    data class Edge(val a: Int, val b: Int, val w: Double, val weak: Boolean = false)
    data class Graph(val nodes: List<Node>, val edges: List<Edge>, val adj: List<List<Int>>, val fams: List<Family> = emptyList(), val famEdges: List<FamEdge> = emptyList()) {
        /**
         * The nodes sharing node [i]'s community colour, as a mask. Grey nodes (loners, the tail) are not a group: for
         * them it is the node and its neighbours.
         */
        fun group(i: Int): BooleanArray {
            val c = nodes[i].color
            if (c < PALETTE_LEN) return BooleanArray(nodes.size) { nodes[it].color == c }
            val m = BooleanArray(nodes.size)
            m[i] = true
            for (j in adj[i]) m[j] = true
            return m
        }
        companion object { val EMPTY = Graph(emptyList(), emptyList(), emptyList()) }
    }

    private class Lcg(var s: Long) {
        fun next(): Double {
            s = (s * 1664525L + 1013904223L) and 0xFFFFFFFFL
            return (s shr 8).toDouble() / 16777216.0
        }
    }

    /** The words of a genre tag: lower case, "&" read as "and", split on non-alphanumerics, "and" dropped, "alt" read as "alternative". */
    private fun tokens(name: String): List<String> =
        name.lowercase().replace("&", " and ").split(Regex("[^\\p{L}\\p{N}]+")).filter { it.isNotEmpty() && it != "and" }.map { if (it == "alt") "alternative" else it }

    /**
     * The merge key of a genre tag: its words joined. "Hip-Hop", "hip hop" and "Hip Hop" agree; so do "Drum & Bass" and
     * "Drum and Bass".
     */
    fun genreKey(name: String): String {
        val out = tokens(name).joinToString("")
        return if (out.isEmpty()) name.trim().lowercase() else out
    }

    /** The built-in tables ([GenreKnowledge]) keyed by [genreKey]. */
    private class Know {
        val alias = HashMap<String, String>()
        val parents = HashMap<String, List<String>>()
        val known = HashSet<String>()
        val junk = GenreKnowledge.JUNK.map { genreKey(it) }.toHashSet()
        /** family start key -> index into [GenreKnowledge.FAMILIES] */
        val famRoot = HashMap<String, Int>()
        init {
            GenreKnowledge.FAMILIES.forEachIndexed { f, (_, roots) -> for (r in roots) famRoot.getOrPut(genreKey(r)) { f } }
            for ((c, tags) in GenreKnowledge.ALIASES) for (t in tags) alias[genreKey(t)] = c
            for ((c, ps) in GenreKnowledge.PARENTS) {
                val v = ps.map { genreKey(it) }
                known.add(genreKey(c)); known.addAll(v)
                parents[genreKey(c)] = v
            }
        }
    }
    private val know by lazy { Know() }

    /** Tags that are not genres: no letters at all (digits, symbols), a URL or domain, "Other"/"Unknown"/"Genre" and the like. */
    fun isJunk(tag: String): Boolean {
        val t = tag.trim().lowercase()
        if (t.none { it.isLetter() }) return true
        if (t.contains("http") || t.contains("www.") || t.contains("://")) return true
        if (t.none { it.isWhitespace() }) {
            val dot = t.lastIndexOf('.')
            if (dot > 0 && t.substring(dot + 1) in setOf("com", "net", "org", "ru", "info", "biz", "ua", "de", "cc", "tv", "io", "me", "xyz", "su")) return true
        }
        val k = genreKey(t)
        return k in know.junk || GenreKnowledge.JUNK_PARTS.any { k.contains(genreKey(it)) }
    }

    /** What the map reads a tag as: null for junk, the canonical name for a known alias or translation, else the tag. */
    fun canonical(tag: String): String? = if (isJunk(tag)) null else know.alias[genreKey(tag)] ?: tag.trim()

    /** Family names in drawing order: the table's, then "Other". */
    fun familyNames(): List<String> = GenreKnowledge.FAMILIES.map { it.first } + OTHER

    /**
     * The family a genre tag belongs to, as an index into [familyNames] ("Other" is the last). [overrides] (genreKey of a
     * name -> family name, as a server would send them) win over the table; a value that is not a family is Other.
     * Otherwise the genre's parents are walked (the primary first, as far as 8 steps) to the first genre that starts a
     * family; a name the table does not list is read through the longest known word run inside it ("Chicago Blues").
     */
    fun familyIndex(name: String, overrides: Map<String, String> = emptyMap()): Int {
        val other = GenreKnowledge.FAMILIES.size
        val canon = canonical(name) ?: name
        val key = genreKey(canon)
        overrides[key]?.let { v -> val i = GenreKnowledge.FAMILIES.indexOfFirst { it.first.equals(v.trim(), ignoreCase = true) }; return if (i >= 0) i else other }
        return familyWalk(key, tokens(canon), 0) ?: other
    }

    /** [familyIndex] as a name. */
    fun familyOf(name: String, overrides: Map<String, String> = emptyMap()): String = familyNames()[familyIndex(name, overrides)]

    private fun familyWalk(key: String, toks: List<String>, depth: Int): Int? {
        know.famRoot[key]?.let { return it }
        if (depth >= 8) return null
        val parents = know.parents[key] ?: parentKeys(key, toks)
        for (p in parents) familyWalk(p, emptyList(), depth + 1)?.let { return it }
        return null
    }

    /** The parent keys of a genre: its table entry, or (for a name the table does not list) the longest known word run inside it, rightmost first. Roots have none. */
    private fun parentKeys(key: String, toks: List<String>): List<String> {
        know.parents[key]?.let { return it.take(KNOW_PER_NODE) }
        if (key in know.known) return emptyList()
        for (len in toks.size - 1 downTo 1) for (s in toks.size - len downTo 0) {
            val sub = toks.subList(s, s + len).joinToString("")
            if (sub.length >= 3 && sub in know.known) return listOf(sub)
        }
        return emptyList()
    }

    /**
     * Knowledge links of node i, best first: the node whose whole name is the longest word run inside this one's name,
     * then each parent genre from the table if shown, else the biggest shown sibling under that parent.
     */
    private class Links(val toks: List<List<String>>, val index: Map<String, Int>, val parents: List<List<String>>, val siblings: Map<String, List<Int>>) {
        fun nameLink(i: Int): Int? {
            val t = toks[i]
            for (len in t.size - 1 downTo 1) for (s in t.size - len downTo 0) {
                val k = t.subList(s, s + len).joinToString("")
                if (k.length < 3) continue
                val j = index[k]
                if (j != null && j != i) return j
            }
            return null
        }
        fun of(i: Int): List<Int> {
            val out = ArrayList<Int>()
            nameLink(i)?.let { out.add(it) }
            for (p in parents[i]) {
                val j = index[p]?.takeIf { it != i } ?: siblings[p]?.firstOrNull { it != i }
                if (j != null && j !in out) out.add(j)
            }
            return out
        }
    }

    /**
     * Build the graph from every merged genre. [albums]: every album's artist and genre tags. [overrides] replaces the
     * built-in family of a genre (see [familyIndex]); empty = the table alone.
     */
    fun build(genres: List<GenreIn>, albums: List<AlbumIn>, overrides: Map<String, String> = emptyMap()): Graph {
        // merge tag variants; the node is named after its biggest variant (ties: the smaller name)
        val byKey = HashMap<String, MutableList<GenreIn>>()
        for (g in genres) canonical(g.name)?.let { c -> byKey.getOrPut(genreKey(c)) { ArrayList() }.add(g) }
        val merged = byKey.map { (k, v) ->
            val s = v.sortedWith(compareByDescending<GenreIn> { it.songs }.thenBy { it.name })
            k to GenreIn(s[0].name.trim(), v.sumOf { it.songs.toLong() }.coerceAtMost(Int.MAX_VALUE.toLong()).toInt(), v.sumOf { it.albums.toLong() }.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
        }.sortedWith(compareByDescending<Pair<String, GenreIn>> { it.second.songs }.thenBy { it.second.name })
        val n = merged.size
        if (n == 0) return Graph.EMPTY
        val index = HashMap<String, Int>().apply { merged.forEachIndexed { i, g -> put(g.first, i) } }
        val tagNode = HashMap<String, Int>() // -1 = not on the map

        // overlap on albums (sa) and on artists (sr), keys i * n + j with i < j
        val ca = IntArray(n)
        val cr = IntArray(n)
        val sharedA = HashMap<Long, Int>()
        val sharedR = HashMap<Long, Int>()
        val byArtist = HashMap<String, ArrayList<Int>>()
        for (al in albums) {
            val ids = al.genres.mapNotNull { g -> tagNode.getOrPut(g) { canonical(g)?.let { c -> index[genreKey(c)] } ?: -1 }.takeIf { it >= 0 } }.distinct().sorted()
            for (p in ids.indices) {
                ca[ids[p]]++
                for (q in p + 1 until ids.size) sharedA.merge(ids[p].toLong() * n + ids[q], 1, Int::plus)
            }
            if (al.artist.isNotEmpty()) byArtist.getOrPut(al.artist) { ArrayList() }.addAll(ids)
        }
        for (list in byArtist.values) {
            val ids = list.distinct().sorted()
            for (p in ids.indices) {
                cr[ids[p]]++
                for (q in p + 1 until ids.size) sharedR.merge(ids[p].toLong() * n + ids[q], 1, Int::plus)
            }
        }
        fun weightOf(i: Int, j: Int, sa: Int, sr: Int) = (sa + sr).toDouble() / ((ca[i] + ca[j] - sa) + (cr[i] + cr[j] - sr))

        // strong candidates per node, strongest first (ties: lower partner index); any overlap at all feeds bestAny
        val cand = List(n) { ArrayList<Pair<Double, Int>>() }
        val bestAny = arrayOfNulls<Pair<Double, Int>>(n)
        for (key in (sharedA.keys + sharedR.keys).toSortedSet()) {
            val sa = sharedA[key] ?: 0
            val sr = sharedR[key] ?: 0
            val i = (key / n).toInt()
            val j = (key % n).toInt()
            val w = weightOf(i, j, sa, sr)
            for ((x, y) in listOf(i to j, j to i)) {
                val b = bestAny[x]
                if (b == null || w > b.first + 1e-12) bestAny[x] = w to y
            }
            if (sa < MIN_SHARED && sr < MIN_SHARED) continue
            if (w < MIN_JACCARD) continue
            cand[i].add(w to j)
            cand[j].add(w to i)
        }
        val weight = HashMap<Long, Pair<Double, Boolean>>()
        val keep = ArrayList<Long>()
        for (i in 0 until n) {
            val c = cand[i].sortedWith(compareByDescending<Pair<Double, Int>> { it.first }.thenBy { it.second })
            for ((w, j) in c.take(PER_NODE)) {
                val key = min(i, j).toLong() * n + max(i, j)
                if (weight.put(key, w to false) == null) keep.add(key)
            }
        }
        // every node with any overlap gets at least one edge: the weak fallback, in node order
        val degree = IntArray(n)
        for (k in keep) { degree[(k / n).toInt()]++; degree[(k % n).toInt()]++ }
        for (i in 0 until n) {
            if (degree[i] > 0) continue
            val (w, j) = bestAny[i] ?: continue
            val key = min(i, j).toLong() * n + max(i, j)
            weight[key] = w to true
            keep.add(key)
            degree[i]++; degree[j]++
        }
        addKnowledgeEdges(merged, index, keep, weight, degree)
        keep.sort()
        val edges = keep.map { Edge((it / n).toInt(), (it % n).toInt(), weight.getValue(it).first, weight.getValue(it).second) }
        return finish(merged, edges, merged.map { familyIndex(it.second.name, overrides) })
    }

    /** A genre as the server cleaned it: label, family and counts (`/v1/genres/clean`, `/v1/genres/graph`). */
    data class CleanGenre(val label: String, val family: String, val songs: Int, val albums: Int)

    /** Edges at or under this weight are drawn as the faint fallback links. */
    const val CLEAN_WEAK = 0.15

    /**
     * Build the graph from the server's cleaned genres and edges ([edges] are `(a, b, w)`, indexes into [genres], w 0..1).
     * The nodes are the canonical genres; families come from the server through [familyIndex]'s overrides seam. Layout,
     * communities and the family bubbles are the code [build] uses, so the picture reads the same.
     */
    fun buildClean(genres: List<CleanGenre>, edges: List<Triple<Int, Int, Double>>): Graph {
        if (genres.isEmpty()) return Graph.EMPTY
        val order = genres.indices.sortedWith(compareByDescending<Int> { genres[it].songs }.thenBy { genres[it].label })
        val slot = IntArray(genres.size)
        order.forEachIndexed { newIdx, old -> slot[old] = newIdx }
        val overrides = HashMap<String, String>()
        for (g in genres) {
            overrides[genreKey(g.label)] = g.family
            canonical(g.label)?.let { overrides[genreKey(it)] = g.family }
        }
        val merged = order.map { genreKey(genres[it].label) to GenreIn(genres[it].label, genres[it].songs, genres[it].albums) }
        val seen = HashSet<Long>()
        val es = ArrayList<Edge>()
        for ((a, b, w) in edges) {
            if (a !in genres.indices || b !in genres.indices || a == b) continue
            val x = min(slot[a], slot[b]); val y = max(slot[a], slot[b])
            if (seen.add(x.toLong() * genres.size + y)) es.add(Edge(x, y, w.coerceIn(0.0, 1.0), w <= CLEAN_WEAK))
        }
        es.sortWith(compareBy<Edge> { it.a }.thenBy { it.b })
        return finish(merged, es, merged.map { familyIndex(it.second.name, overrides) })
    }

    /** Everything after the edges are known: communities, families, layout, sizes. [merged] is sorted by songs; [rawFam] indexes [familyNames]. */
    private fun finish(merged: List<Pair<String, GenreIn>>, edges: List<Edge>, rawFam: List<Int>): Graph {
        val n = merged.size
        val adj = List(n) { ArrayList<Int>() }
        for (e in edges) { adj[e.a].add(e.b); adj[e.b].add(e.a) }

        val songs = merged.map { it.second.songs }
        val maxSongs = max(1, songs.max()).toDouble()
        val size = songs.map { sqrt(it / maxSongs) }
        val community = communities(n, edges, songs)
        // family per node (index into familyNames()), then compact to the families that have members
        val names = familyNames()
        val used = rawFam.distinct().sorted()
        val slot = IntArray(names.size) { -1 }
        used.forEachIndexed { k, f -> slot[f] = k }
        val fam = rawFam.map { slot[it] }
        val pos = layout(n, edges, size, fam, used.size)

        // members of each family, biggest first (merged is already sorted by songs, then name)
        val members = List(used.size) { ArrayList<Int>() }
        val rank = IntArray(n)
        for (i in 0 until n) { rank[i] = members[fam[i]].size; members[fam[i]].add(i) }
        val maxFamSongs = max(1L, members.maxOf { m -> m.sumOf { songs[it].toLong() } }).toDouble()
        val fams = used.mapIndexed { k, f ->
            val m = members[k]
            val cx = m.sumOf { pos[it].first } / m.size
            val cy = m.sumOf { pos[it].second } / m.size
            val total = m.sumOf { songs[it].toLong() }
            Family(
                names[f], min(f, FAMILY_COLORS.size - 1), cx, cy, min(total, Int.MAX_VALUE.toLong()).toInt(),
                m.sumOf { merged[it].second.albums.toLong() }.coerceAtMost(Int.MAX_VALUE.toLong()).toInt(),
                sqrt(total / maxFamSongs), m.toList(), m.maxOf { sqrt((pos[it].first - cx) * (pos[it].first - cx) + (pos[it].second - cy) * (pos[it].second - cy)) },
            )
        }
        val nodes = (0 until n).map { i ->
            Node(merged[i].second.name, merged[i].second.songs, merged[i].second.albums, pos[i].first, pos[i].second, size[i], min(community[i], PALETTE_LEN), fam[i], rank[i])
        }
        return Graph(nodes, edges, adj, fams, familyEdges(edges, fam, fams.size))
    }

    /** Genre edges that cross families, summed per family pair; each family keeps its [FAM_PER] strongest. */
    fun familyEdges(edges: List<Edge>, fam: List<Int>, nf: Int): List<FamEdge> {
        val sum = HashMap<Pair<Int, Int>, Pair<Double, Int>>()
        for (e in edges) {
            val a = fam[e.a]; val b = fam[e.b]
            if (a != b) sum.merge(min(a, b) to max(a, b), e.w to 1) { x, y -> (x.first + y.first) to (x.second + y.second) }
        }
        val all = sum.entries.sortedWith(compareByDescending<Map.Entry<Pair<Int, Int>, Pair<Double, Int>>> { it.value.first }.thenBy { it.key.first }.thenBy { it.key.second })
        val kept = IntArray(nf)
        val out = ArrayList<FamEdge>()
        for ((k, v) in all) {
            if (kept[k.first] < FAM_PER || kept[k.second] < FAM_PER) {
                kept[k.first]++; kept[k.second]++
                out += FamEdge(k.first, k.second, v.first, v.second)
            }
        }
        return out.sortedWith(compareBy({ it.a }, { it.b }))
    }

    /** Weak knowledge edges for what overlap left alone, then one edge per small component towards the main graph. */
    private fun addKnowledgeEdges(merged: List<Pair<String, GenreIn>>, index: Map<String, Int>, keep: ArrayList<Long>, weight: HashMap<Long, Pair<Double, Boolean>>, degree: IntArray) {
        val n = merged.size
        val toks = merged.map { tokens(canonical(it.second.name) ?: it.second.name) }
        val parents = (0 until n).map { parentKeys(merged[it].first, toks[it]) }
        val siblings = HashMap<String, ArrayList<Int>>()
        for ((i, ps) in parents.withIndex()) for (p in ps) siblings.getOrPut(p) { ArrayList() }.add(i)
        val links = Links(toks, index, parents, siblings)
        fun add(i: Int, j: Int): Boolean {
            val key = min(i, j).toLong() * n + max(i, j)
            if (weight.containsKey(key)) return false
            weight[key] = KNOW_W to true
            keep.add(key)
            degree[i]++; degree[j]++
            return true
        }
        for (i in 0 until n) if (degree[i] == 0) for (j in links.of(i).take(KNOW_PER_NODE)) add(i, j)
        // tie each component but the biggest to the rest through a knowledge link; repeat until nothing more connects
        while (true) {
            val uf = IntArray(n) { it }
            fun find(x: Int): Int {
                var r = x
                while (uf[r] != r) r = uf[r]
                var c = x
                while (uf[c] != r) { val nx = uf[c]; uf[c] = r; c = nx }
                return r
            }
            for (k in keep) {
                val ra = find((k / n).toInt()); val rb = find((k % n).toInt())
                uf[max(ra, rb)] = min(ra, rb)
            }
            val root = IntArray(n) { find(it) }
            val size = HashMap<Int, Int>()
            for (r in root) size.merge(r, 1, Int::plus)
            val main = size.entries.sortedWith(compareByDescending<Map.Entry<Int, Int>> { it.value }.thenBy { it.key }).first().key
            val comps = size.entries.filter { it.key != main && it.value > 1 }.sortedWith(compareByDescending<Map.Entry<Int, Int>> { it.value }.thenBy { it.key })
            var done = false
            for (c in comps) {
                val r = c.key
                // prefer a link into the main component, else into any other
                var best: Triple<Boolean, Int, Int>? = null
                for (u in 0 until n) {
                    if (root[u] != r) continue
                    for (v in links.of(u)) if (root[v] != r) {
                        val cand = Triple(root[v] == main, u, v)
                        if (best == null || (cand.first && !best.first)) best = cand
                    }
                }
                if (best != null) {
                    done = add(best.second, best.third) || done
                    break // components changed: recompute
                }
            }
            if (!done) break
        }
    }

    private fun communities(n: Int, edges: List<Edge>, songs: List<Int>): List<Int> {
        val nb = List(n) { ArrayList<Pair<Int, Double>>() }
        for (e in edges) { nb[e.a].add(e.b to e.w); nb[e.b].add(e.a to e.w) }
        val label = IntArray(n) { it }
        repeat(20) {
            var changed = false
            for (i in 0 until n) {
                if (nb[i].isEmpty()) continue
                val tally = ArrayList<Pair<Int, Double>>()
                for ((j, w) in nb[i]) {
                    val k = tally.indexOfFirst { it.first == label[j] }
                    if (k >= 0) tally[k] = tally[k].first to tally[k].second + w else tally.add(label[j] to w)
                }
                var bestL = Int.MAX_VALUE
                var bestW = -1.0
                for ((l, w) in tally) if (w > bestW + 1e-12 || (w > bestW - 1e-12 && l < bestL)) { bestL = l; bestW = w }
                if (bestL != label[i]) { label[i] = bestL; changed = true }
            }
            if (!changed) return@repeat
        }
        val total = HashMap<Int, Pair<Long, Int>>()
        for (i in 0 until n) total.merge(label[i], songs[i].toLong() to 1) { a, b -> (a.first + b.first) to (a.second + b.second) }
        val ranked = total.entries.filter { it.value.second > 1 }
            .sortedWith(compareByDescending<Map.Entry<Int, Pair<Long, Int>>> { it.value.first }.thenBy { it.key })
        val rank = HashMap<Int, Int>().apply { ranked.forEachIndexed { r, e -> put(e.key, r) } }
        return (0 until n).map { rank[label[it]] ?: PALETTE_LEN }
    }

    /**
     * Fruchterman-Reingold over every genre from a seeded start (each family in its own sector, biggest nearest the middle),
     * a fixed number of iterations with a cooling step. Besides the edge springs every genre is pulled to its family's
     * current centroid, so each family ends up as one cluster. Scaled so the furthest genre sits at radius 1.
     */
    private fun layout(n: Int, edges: List<Edge>, size: List<Double>, fam: List<Int>, nf: Int): List<Pair<Double, Double>> {
        val p = forceLayout(n, edges.map { Triple(it.a, it.b, if (it.weak) WEAK_SPRING else 0.4 + it.w) }, size, fam, nf)
        var far = 1e-6
        for (q in p) far = max(far, sqrt(q.first * q.first + q.second * q.second))
        return p.map { it.first / far to it.second / far }
    }

    private fun forceLayout(n: Int, edges: List<Triple<Int, Int, Double>>, size: List<Double>, fam: List<Int>, nf: Int): List<Pair<Double, Double>> {
        val rng = Lcg(0x5EED1234L)
        val px = DoubleArray(n)
        val py = DoubleArray(n)
        for (i in 0 until n) {
            val a = fam[i] * 2 * PI / max(nf, 1) + (rng.next() - 0.5) * 0.9
            val r = sqrt((i + 0.5) / n) * 0.8
            px[i] = r * cos(a); py[i] = r * sin(a)
        }
        val k = sqrt(4.0 / n) * 0.9
        val dx = DoubleArray(n)
        val dy = DoubleArray(n)
        for (it in 0 until ITERATIONS) {
            val t = 0.12 * (1.0 - it.toDouble() / ITERATIONS) + 0.002
            dx.fill(0.0); dy.fill(0.0)
            for (i in 0 until n) for (j in i + 1 until n) {
                val ex = px[i] - px[j]
                val ey = py[i] - py[j]
                val dist = max(sqrt(ex * ex + ey * ey), 1e-3)
                val minD = k * 0.9 * (size[i] + size[j] + 0.5)
                var f = k * k / dist
                if (dist < minD) f += (minD - dist) * 4.0 / dist * k
                if (fam[i] != fam[j]) f *= FAMILY_REPEL
                val fx = ex / dist * f
                val fy = ey / dist * f
                dx[i] += fx; dy[i] += fy; dx[j] -= fx; dy[j] -= fy
            }
            // every genre is drawn to the centroid of its family
            val cx = DoubleArray(nf); val cy = DoubleArray(nf); val cn = IntArray(nf)
            for (i in 0 until n) { cx[fam[i]] += px[i]; cy[fam[i]] += py[i]; cn[fam[i]]++ }
            for (i in 0 until n) {
                val ex = px[i] - cx[fam[i]] / cn[fam[i]]
                val ey = py[i] - cy[fam[i]] / cn[fam[i]]
                val dist = max(sqrt(ex * ex + ey * ey), 1e-3)
                val f = dist * dist / (k * 2.4) * FAMILY_PULL
                dx[i] -= ex / dist * f
                dy[i] -= ey / dist * f
            }
            for ((ea, eb, ew) in edges) {
                val ex = px[ea] - px[eb]
                val ey = py[ea] - py[eb]
                val dist = max(sqrt(ex * ex + ey * ey), 1e-3)
                val f = dist * dist / (k * 2.4) * ew
                val fx = ex / dist * f
                val fy = ey / dist * f
                dx[ea] -= fx; dy[ea] -= fy; dx[eb] += fx; dy[eb] += fy
            }
            for (i in 0 until n) {
                dx[i] -= px[i] * 3.0 * k
                dy[i] -= py[i] * 3.0 * k
                val len = max(sqrt(dx[i] * dx[i] + dy[i] * dy[i]), 1e-9)
                val step = min(len, t)
                px[i] += dx[i] / len * step
                py[i] += dy[i] / len * step
            }
        }
        return (0 until n).map { px[it] to py[it] }
    }

    /**
     * The detail level for a zoom, with hysteresis: 0 = family bubbles, 1 = major genres, 2 = every genre. A level is
     * entered at [Z_MAJOR] / [Z_ALL] and only left again once the zoom has dropped [LOD_EXIT] below that, so a view resting
     * on a boundary does not flicker. [prev] is the level shown before (0 at the start).
     */
    fun lodLevel(zoom: Double, prev: Int): Int {
        fun reach(z: Double, level: Int) = if (prev >= level) zoom >= z * LOD_EXIT else zoom >= z
        return if (!reach(Z_MAJOR, 1)) 0 else if (reach(Z_ALL, 2)) 2 else 1
    }

    /** Smallest [Node.size] a genre needs to show at level 1; it falls with the zoom (level 0 shows none, level 2 all). */
    fun minSize(level: Int, zoom: Double): Double = when (level) {
        0 -> Double.POSITIVE_INFINITY
        1 -> max(0.75 * (Z_MAJOR / max(zoom, Z_MAJOR)).pow(1.5), 0.12)
        else -> 0.0
    }

    /** The visible part of the map in graph units. */
    data class View(val x0: Double, val y0: Double, val x1: Double, val y1: Double) {
        fun contains(x: Double, y: Double, margin: Double): Boolean {
            val mx = (x1 - x0) * margin; val my = (y1 - y0) * margin
            return x >= x0 - mx && x <= x1 + mx && y >= y0 - my && y <= y1 + my
        }
    }

    /**
     * What should be on screen for a level, zoom and viewport: [open] `[f]` = family f has split into its genres, [show]
     * `[i]` = genre i is drawn. Only families in view (their centroid or any member, with a margin) open; the rest stay
     * bubbles. Within an open family a genre shows if it is big enough for the zoom ([minSize]) or is one of its
     * [ALWAYS_TOP] biggest.
     */
    class Targets(val open: BooleanArray, val show: BooleanArray)

    fun lodTargets(g: Graph, level: Int, zoom: Double, view: View): Targets {
        val open = BooleanArray(g.fams.size) { f ->
            val fam = g.fams[f]
            level >= 1 && (view.contains(fam.x, fam.y, 0.2) || fam.members.any { view.contains(g.nodes[it].x, g.nodes[it].y, 0.2) })
        }
        val thr = minSize(level, zoom)
        return Targets(open, BooleanArray(g.nodes.size) { i -> val n = g.nodes[i]; open[n.fam] && (level >= 2 || n.size >= thr || n.rank < ALWAYS_TOP) })
    }

    /**
     * Where tapping family [f] should take the view: the zoom (graph centre `(f.x, f.y)`) at which its members fill the
     * view, kept between "just opened" and "short of every genre". The map is drawn with `base * zoom` px per unit and
     * `base = min(w, h) / 2 * 0.86`.
     */
    fun familyFocus(g: Graph, f: Int): Double = (1.0 / (0.86 * (g.fams[f].spread + 0.12))).coerceIn(Z_MAJOR * FOCUS_MIN, Z_ALL * FOCUS_MAX)

    /** One easing step of a cross-fade value towards [target] over [dt] seconds (exponential, snaps when close). */
    fun ease(cur: Double, target: Double, dt: Double): Double {
        val next = cur + (target - cur) * (1.0 - exp(-max(dt, 0.0) * EASE_RATE))
        return if (abs(target - next) < 0.01) target else next
    }

    /** Where a genre is drawn: between its family's centroid ([open] = 0, still a bubble) and its own layout position (1). */
    fun drawnPos(g: Graph, i: Int, open: Double): Pair<Double, Double> {
        val n = g.nodes[i]; val f = g.fams[n.fam]
        return (f.x * (1.0 - open) + n.x * open) to (f.y * (1.0 - open) + n.y * open)
    }

    /** Reach of the proximity labels in screen px at this zoom (times the density on Android): 120 at zoom 1, growing with the square root of the zoom, clamped to 90..180. */
    fun reach(zoom: Double): Double = PROX_REACH * sqrt(zoom).coerceIn(0.75, 1.5)

    /** Proximity strength 0..1 for a node [d] px from the pointer: full inside half the reach, then a smooth fade to nothing at the reach. */
    fun proxAlpha(d: Double, reach: Double): Double {
        val t = ((reach - max(d, 0.0)) / (reach * 0.5)).coerceIn(0.0, 1.0)
        return t * t * (3.0 - 2.0 * t)
    }

    /** Smallest node size (0..1) that always gets a label at this zoom (more labels as you zoom in); [placeLabels] decides which fit. */
    fun labelThreshold(zoom: Double): Double = 0.42 / max(zoom, 0.8).pow(1.5)

    /** A label to place: the node's screen centre and radius, the label's size, and whether it must be drawn even if it overlaps. */
    data class LabelReq(val x: Double, val y: Double, val r: Double, val w: Double, val h: Double, val force: Boolean)

    /**
     * Simple collision avoidance. [items] come in priority order (forced first, then by song count). Each label tries
     * below, above, right, then left of its node and takes the first spot that does not overlap one already placed; if
     * none fits it is skipped (or, when forced, placed below). Returns each label's top-left corner.
     */
    fun placeLabels(items: List<LabelReq>): List<Pair<Double, Double>?> {
        val pad = 2.0
        val placed = ArrayList<DoubleArray>()
        val out = ArrayList<Pair<Double, Double>?>()
        for (it in items) {
            val spots = listOf(
                (it.x - it.w / 2) to (it.y + it.r + 2),
                (it.x - it.w / 2) to (it.y - it.r - 2 - it.h),
                (it.x + it.r + 3) to (it.y - it.h / 2),
                (it.x - it.r - 3 - it.w) to (it.y - it.h / 2),
            )
            val free = { s: Pair<Double, Double> -> placed.all { p -> s.first + it.w + pad <= p[0] || p[0] + p[2] + pad <= s.first || s.second + it.h + pad <= p[1] || p[1] + p[3] + pad <= s.second } }
            val spot = spots.firstOrNull(free) ?: if (it.force) spots[0] else null
            if (spot != null) placed.add(doubleArrayOf(spot.first, spot.second, it.w, it.h))
            out.add(spot)
        }
        return out
    }
}
