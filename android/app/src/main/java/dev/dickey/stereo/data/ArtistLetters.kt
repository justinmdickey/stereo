package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Artist
import java.text.Normalizer

/** One row of the A–Z artist layout: a letter header (list mode only) or an artist. */
sealed interface ArtistEntry {
    data class Header(val letter: String) : ArtistEntry
    data class Item(val artist: Artist) : ArtistEntry
}

/** Pure logic behind the Artists tab: A–Z ordering without a leading "The ", letter buckets, jump targets, recent artists. */
object ArtistLetters {
    /** The scroller's letters, in display order; "#" (digits and symbols) is last, like the A–Z sections. */
    val LETTERS: List<String> = ('A'..'Z').map { it.toString() } + "#"

    /** Lower-case sort key: trimmed, with a leading "The " dropped ("The Beatles" files under B). A bare "The" stays. */
    fun sortKey(name: String): String {
        val n = name.trim()
        val stripped = if (n.length > 4 && n.startsWith("the ", ignoreCase = true)) n.substring(4).trimStart() else n
        return stripped.ifEmpty { n }.lowercase()
    }

    /** "A".."Z" for the first letter of the sort key (accents folded: É is E), else "#". */
    fun letter(name: String): String {
        val c = sortKey(name).firstOrNull { it.isLetterOrDigit() } ?: return "#"
        if (!c.isLetter()) return "#"
        val base = Normalizer.normalize(c.toString(), Normalizer.Form.NFD).firstOrNull()?.uppercaseChar() ?: return "#"
        return if (base in 'A'..'Z') base.toString() else "#"
    }

    private fun rank(letter: String) = if (letter == "#") 1 else 0

    /** A–Z by sort key, "#" artists last. */
    fun sorted(artists: List<Artist>): List<Artist> =
        artists.sortedWith(compareBy<Artist>({ rank(letter(it.name)) }, { sortKey(it.name) }, { it.name }))

    /** [sorted] artists as rows, with a header before each letter when [withHeaders]. */
    fun entries(sortedArtists: List<Artist>, withHeaders: Boolean): List<ArtistEntry> = buildList {
        var current: String? = null
        for (a in sortedArtists) {
            val l = letter(a.name)
            if (withHeaders && l != current) add(ArtistEntry.Header(l))
            current = l
            add(ArtistEntry.Item(a))
        }
    }

    /** Index in [entries] of the first row (header or artist) of each letter that has artists. */
    fun firstIndexByLetter(entries: List<ArtistEntry>): Map<String, Int> {
        val out = LinkedHashMap<String, Int>()
        entries.forEachIndexed { i, e ->
            val l = when (e) { is ArtistEntry.Header -> e.letter; is ArtistEntry.Item -> letter(e.artist.name) }
            out.putIfAbsent(l, i)
        }
        return out
    }

    /** Where tapping [letter] lands: its own first row, else the next letter that has artists, else the last one; null when empty. */
    fun jumpIndex(letter: String, firstIndex: Map<String, Int>): Int? {
        firstIndex[letter]?.let { return it }
        val from = LETTERS.indexOf(letter)
        for (i in from + 1 until LETTERS.size) firstIndex[LETTERS[i]]?.let { return it }
        return firstIndex.values.maxOrNull()
    }

    /** Fewest px a scroller letter may be given; below it the strip shows only every [stride]th letter. */
    const val MIN_SLOT_DP = 16f

    /**
     * Show every Nth letter so that letters are at least [minSlot] apart in a strip [height] tall (27 equal slots);
     * 1 = all letters. The skipped slots still map to their own letter when touched.
     */
    fun stride(height: Float, minSlot: Float): Int {
        if (height <= 0f || minSlot <= 0f) return 1
        val slot = height / LETTERS.size
        return kotlin.math.ceil(minSlot / slot).toInt().coerceIn(1, LETTERS.size)
    }

    /** What slot [i] of the strip draws at [stride]: its letter, a "•" in the middle of a skipped run, or nothing. */
    fun slotLabel(i: Int, stride: Int): String? = when {
        stride <= 1 -> LETTERS[i]
        i % stride == 0 || i == LETTERS.lastIndex -> LETTERS[i]
        i % stride == stride / 2 && i < LETTERS.lastIndex -> "\u2022"
        else -> null
    }

    /** Columns of the artist grid for a [widthDp]-wide grid area: 3 on a phone, more as it widens (about [cellDp] per cell). */
    fun gridColumns(widthDp: Float, cellDp: Float = 104f, gapDp: Float = 8f): Int =
        ((widthDp + gapDp) / (cellDp + gapDp)).toInt().coerceAtLeast(3)

    /** The scroller letter under a touch at [y] in a column [height] px tall; clamped to the ends. */
    fun letterAt(y: Float, height: Float): String {
        if (height <= 0f) return LETTERS.first()
        val i = (y / height * LETTERS.size).toInt().coerceIn(0, LETTERS.lastIndex)
        return LETTERS[i]
    }

    /**
     * Distinct artists of [albums] (already newest-played first), resolved against the library by id; albums whose artist
     * isn't in the library (or has no artist id) are skipped. At most [limit].
     */
    fun recentArtists(albums: List<Album>, library: Collection<Artist>, limit: Int = 10): List<Artist> {
        val byId = library.associateBy { it.id }
        val seen = HashSet<String>()
        val out = ArrayList<Artist>()
        for (album in albums) {
            val id = album.artistId ?: continue
            val artist = byId[id] ?: continue
            if (seen.add(id)) out += artist
            if (out.size >= limit) break
        }
        return out
    }
}
