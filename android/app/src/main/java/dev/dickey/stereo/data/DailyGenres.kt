package dev.dickey.stereo.data

import dev.dickey.stereo.api.Genre
import kotlin.random.Random

/** One Daily Mix: its [label], the raw library tags to draw songs from (biggest first) and the [family] it counts under. */
data class DailyPick(val label: String, val tags: List<String>, val family: String)

/**
 * Which genres the Daily Mixes are built on (docs/design.md, "Mixes"). Mirrors Linux's `daily_genres.rs`.
 *
 * Raw tags are first merged into groups: with the server's cleaned genres ([GenreStore]) a tag is its canonical genre;
 * without them (server unreachable, cache empty) tags merge locally by words (case, "&"/"and", hyphens) and a tag that
 * contains another played tag as a whole word joins it ("punk rock" under "punk"). A group's mix draws from all its
 * member tags.
 *
 * Picking: up to [HISTORY_MAX] groups from the genres of your frequent albums (most albums first, ties A-Z), at most
 * [PER_FAMILY] per family. The rest, up to [MAX], come from library genres you play less that have at least
 * [MIN_SONGS] songs, always from the family with the fewest mixes so far and chosen by the day's seed, so the choice
 * is stable for the day but changes tomorrow. A family the table does not know ("Other") never counts against the cap.
 */
object DailyGenres {
    const val MAX = 6
    const val HISTORY_MAX = 4
    const val PER_FAMILY = 2
    const val MIN_SONGS = 40
    private const val OTHER = GenreMap.OTHER

    private class Group(val id: String, var label: String, var family: String, val words: List<String>?) {
        var weight = 0
        var songs = 0
        val tags = LinkedHashMap<String, Int>() // lower-cased tag -> songs (display kept in [shown])
        val shown = HashMap<String, String>()
        fun add(tag: String, songCount: Int) {
            val k = tag.trim().lowercase()
            tags[k] = maxOf(tags[k] ?: 0, songCount)
            shown.putIfAbsent(k, tag.trim())
        }
    }

    /**
     * [history]: one raw genre tag per frequent album (blank = none). [library]: the library's raw genres with song counts.
     * [store]: the cleaned genres, or null. Returns up to [MAX] picks.
     */
    fun pick(history: List<String>, library: List<Genre>, store: GenreStore?, seed: Long, max: Int = MAX): List<DailyPick> {
        val clean = store?.takeIf { it.ready }
        val groups = LinkedHashMap<String, Group>()

        fun base(tag: String): Group? {
            val t = tag.trim()
            if (t.isEmpty() || GenreMap.isJunk(t)) return null
            val key = clean?.resolve(t)
            if (key != null) {
                val c = clean.canon.getValue(key)
                return groups.getOrPut("c:$key") { Group("c:$key", c.label, c.family, null) }
            }
            val words = GenreMap.tokens(t).ifEmpty { listOf(t.lowercase()) }
            val id = "t:" + words.joinToString("")
            return groups.getOrPut(id) { Group(id, t, GenreMap.familyOf(t), words) }
        }

        // Played groups
        val played = LinkedHashMap<String, Group>()
        for (tag in history) base(tag)?.let { g -> g.weight++; g.add(tag, 0); played[g.id] = g }
        // A local group that contains another played local group as a whole-word run folds into it.
        val anchors = played.values.filter { it.words != null }
        fun anchorFor(words: List<String>, self: String?): Group? =
            anchors.filter { a -> a.id != self && a.words!!.size < words.size && containsRun(words, a.words) }
                .sortedWith(compareBy({ -it.weight }, { it.words!!.size }, { it.id })).firstOrNull()
        val merged = LinkedHashMap<String, Group>()
        for (g in played.values) {
            val target = g.words?.let { anchorFor(it, g.id) }
            val root = target ?: g
            val into = merged.getOrPut(root.id) { Group(root.id, root.label, root.family, root.words) }
            into.weight += g.weight
            g.tags.forEach { (k, v) -> into.add(g.shown[k] ?: k, v) }
        }
        // The group a tag ends up in after folding.
        fun finalId(tag: String): String? {
            val g = base(tag) ?: return null
            val target = g.words?.let { anchorFor(it, g.id) }
            return (target ?: g).id
        }
        // Library: sizes and member tags.
        val lib = LinkedHashMap<String, Group>()
        for (gen in library) {
            val id = finalId(gen.value) ?: continue
            val g = lib.getOrPut(id) {
                merged[id]?.let { Group(it.id, it.label, it.family, it.words) }
                    ?: groups.getValue(id).let { Group(it.id, it.label, it.family, it.words) }
            }
            g.songs += gen.songCount
            g.add(gen.value, gen.songCount)
        }
        // groups registered only for lookup must not leak into the picks
        fun members(g: Group): List<String> {
            val all = LinkedHashMap<String, Pair<String, Int>>()
            for (src in listOfNotNull(merged[g.id], lib[g.id])) src.tags.forEach { (k, v) ->
                val old = all[k]
                all[k] = (src.shown[k] ?: k) to maxOf(v, old?.second ?: 0)
            }
            return all.values.sortedWith(compareBy({ -it.second }, { it.first })).map { it.first }
        }

        val famCount = HashMap<String, Int>()
        fun famKey(g: Group) = if (g.family == OTHER) "other:" + g.id else g.family
        fun allowed(g: Group) = (famCount[famKey(g)] ?: 0) < PER_FAMILY
        val out = ArrayList<Group>()
        fun take(g: Group) { out += g; famCount.merge(famKey(g), 1, Int::plus) }

        val byWeight = merged.values.sortedWith(compareBy({ -it.weight }, { it.label.lowercase() }))
        for (g in byWeight) if (out.size < minOf(HISTORY_MAX, max) && allowed(g)) take(g)

        val used = out.map { it.id }.toSet() + merged.keys
        val candidates = lib.values.filter { it.id !in used && it.songs >= MIN_SONGS }
            .sortedBy { it.id }.shuffled(Random(seed)).toMutableList()
        while (out.size < max) {
            val open = candidates.filter { allowed(it) }
            if (open.isEmpty()) break
            val least = open.minOf { famCount[famKey(it)] ?: 0 }
            val g = open.first { (famCount[famKey(it)] ?: 0) == least }
            candidates.remove(g)
            take(g)
        }
        // Still short (a thin library): the played groups the history cap held back, family cap permitting.
        for (g in byWeight) if (out.size < max && g !in out && allowed(g)) take(g)

        return out.map { DailyPick(it.label, members(it), it.family) }
    }

    private fun containsRun(words: List<String>, run: List<String>): Boolean =
        run.isNotEmpty() && (0..words.size - run.size).any { s -> words.subList(s, s + run.size) == run }
}
