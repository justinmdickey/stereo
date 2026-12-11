package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Song
import java.time.Instant
import kotlin.random.Random

/** A song in a generated mix, with the one-line reason it is there ("★ starred", "last played 14 months ago"). */
data class MixSong(val song: Song, val why: String)

/** A cover colour pair (ARGB), kept free of Compose so it is unit-testable. */
data class Swatch(val bg: Long, val fg: Long)

object Swatches {
    /** The mockups' tile colours. */
    val palette = listOf(
        Swatch(0xFF1E2A38, 0xFF3A5270),
        Swatch(0xFF3A2F14, 0xFF7A6224),
        Swatch(0xFF3B2A1E, 0xFF7A5232),
        Swatch(0xFF2A1616, 0xFF5E2C2C),
        Swatch(0xFF2B1A33, 0xFF5A3470),
        Swatch(0xFF1F2B12, 0xFF3E5A1E),
        Swatch(0xFF2E2410, 0xFF5C4818),
        Swatch(0xFF14262A, 0xFF285058),
        Swatch(0xFF331A14, 0xFF6E3424),
        Swatch(0xFF1C1C2E, 0xFF383862),
    )

    /** Same key, same colours, on every launch (String.hashCode is specified, unlike Object.hashCode). */
    fun forKey(key: String): Swatch = palette[(key.lowercase().hashCode() and Int.MAX_VALUE) % palette.size]
}

/**
 * The mix recipes: plain functions from songs the repository already fetched to a list of [MixSong]. Everything that looks
 * random is seeded, so the same day gives the same mix. "Played" data is Navidrome's per-user playCount / played.
 */
object MixRecipes {
    const val MAX = 50
    private const val DAY_MS = 86_400_000L
    /** "Not played in a while" for Rediscover. */
    const val STALE_DAYS = 183

    /** Seed for one mix on one day. [regen] bumps with every "New mix". */
    fun seed(epochDay: Long, mixId: String, regen: Int = 0): Long =
        epochDay * 1_000_003L + (mixId.hashCode().toLong() and 0xFFFFFFFFL) * 31L + regen * 7_919L

    /** Navidrome sends a zero time ("0001-01-01...") for "never"; treat that and garbage as null. */
    fun parseMillis(iso: String?): Long? =
        runCatching { Instant.parse(iso!!).toEpochMilli() }.getOrNull()?.takeIf { it > 0 }

    fun unplayed(s: Song) = (s.playCount ?: 0) == 0

    fun lastPlayed(s: Song): Long? = parseMillis(s.played)

    /** "last played 3 weeks ago", "... 14 months ago", "... 2 years ago". */
    fun playedAgo(nowMs: Long, playedMs: Long): String {
        val days = ((nowMs - playedMs) / DAY_MS).coerceAtLeast(0)
        val months = days / 30
        val text = when {
            days < 1 -> "today"
            days < 14 -> "$days days ago"
            days < 60 -> "${days / 7} weeks ago"
            months < 24 -> "$months months ago"
            else -> "${days / 365} years ago"
        }
        return "last played $text"
    }

    fun plays(n: Int) = if (n == 1) "1 play" else "$n plays"

    private fun <T> List<T>.pick(n: Int, seed: Long): List<T> = shuffled(Random(seed)).take(n)

    /**
     * Rediscover: favourites, plus songs from the albums you play most that you have not played for six months or more.
     * Favourites that are also fresh stay (they are favourites); a favourite never played has no play note.
     */
    fun rediscover(starred: List<Song>, frequentSongs: List<Song>, nowMs: Long, seed: Long): List<MixSong> {
        val out = LinkedHashMap<String, MixSong>()
        for (s in starred) {
            val n = s.playCount ?: 0
            out[s.id] = MixSong(s, if (n > 0) "★ starred, ${plays(n)}" else "★ starred")
        }
        for (s in frequentSongs) {
            if (s.id in out) continue
            val n = s.playCount ?: 0
            val last = lastPlayed(s)
            val stale = last != null && nowMs - last >= STALE_DAYS * DAY_MS
            // Well-played but no timestamp at all also counts as gone quiet.
            if (n > 0 && (stale || (last == null && n >= 3))) {
                out[s.id] = MixSong(s, if (last != null) playedAgo(nowMs, last) else "${plays(n)}, then nothing")
            }
        }
        return out.values.toList().pick(MAX, seed)
    }

    /** Deep cuts: songs nobody played yet, from the albums of artists you play a lot. */
    fun deepCuts(artistSongs: List<Song>, seed: Long): List<MixSong> =
        artistSongs.distinctBy { it.id }.filter(::unplayed).pick(MAX, seed)
            .map { MixSong(it, "never played") }

    /** New to you: songs on the newest albums that you have not played. */
    fun newToYou(newestSongs: List<Song>, seed: Long): List<MixSong> =
        newestSongs.distinctBy { it.id }.filter(::unplayed).pick(MAX, seed)
            .map { MixSong(it, "never played") }

    /** On repeat: the most played songs of the albums you play now, most plays first. Ties break by the seed. */
    fun onRepeat(songs: List<Song>, seed: Long, max: Int = 40): List<MixSong> =
        songs.distinctBy { it.id }.filter { (it.playCount ?: 0) > 0 }
            .shuffled(Random(seed))
            .sortedByDescending { it.playCount ?: 0 }
            .take(max)
            .map { MixSong(it, plays(it.playCount ?: 0)) }

    /** Time machine: songs from albums of [year]. */
    fun timeMachine(songs: List<Song>, year: Int, seed: Long): List<MixSong> =
        songs.distinctBy { it.id }.pick(MAX, seed).map { s ->
            val n = s.playCount ?: 0
            MixSong(s, if (s.starred != null) "★ starred" else if (n > 0) plays(n) else "from $year")
        }

    /** A genre mix: random songs of the genre blended with songs from your frequent albums in it. Your songs go in first. */
    fun genreMix(genre: String, random: List<Song>, frequentInGenre: List<Song>, seed: Long, max: Int = 40): List<MixSong> {
        val mine = frequentInGenre.distinctBy { it.id }
        val mineIds = mine.map { it.id }.toSet()
        // Keep roughly 40% from the user's own albums so a mix is familiar but not a replay of the same eight songs.
        val ownPart = mine.pick((max * 2 / 5), seed)
        val ownIds = ownPart.map { it.id }.toSet()
        val rest = (random.filter { it.id !in ownIds }.distinctBy { it.id } + mine.filter { it.id !in ownIds })
            .distinctBy { it.id }
        val picked = (ownPart + rest.pick(max - ownPart.size, seed + 1)).shuffled(Random(seed + 2))
        return picked.map { s ->
            val n = s.playCount ?: 0
            MixSong(s, if (s.starred != null) "★ starred" else if (n > 0) plays(n) else if (s.id in mineIds) "from your albums" else s.genre ?: genre)
        }
    }

    /** The [n] genres of your most played albums, most albums first, ties A-Z. */
    fun topGenres(albums: List<Album>, n: Int): List<String> =
        albums.mapNotNull { it.genre?.trim()?.takeIf(String::isNotEmpty) }
            .groupingBy { it.lowercase() }.eachCount()
            .let { counts ->
                val display = albums.mapNotNull { it.genre?.trim()?.takeIf(String::isNotEmpty) }.associateBy { it.lowercase() }
                counts.entries.sortedWith(compareBy({ -it.value }, { it.key })).take(n).map { display.getValue(it.key) }
            }

    /** The year for Time machine: one of the years of your frequent albums, picked by the seed (a common year is likelier). */
    fun pickYear(albums: List<Album>, seed: Long): Int? =
        albums.mapNotNull { it.year?.takeIf { y -> y > 1900 } }.takeIf { it.isNotEmpty() }?.let { it[Random(seed).nextInt(it.size)] }

    /** "48 min", "3 h 12 min". */
    fun duration(totalSec: Int): String {
        val m = (totalSec + 30) / 60
        return if (m >= 60) "${m / 60} h ${m % 60} min" else "$m min"
    }
}

/** What the genre page derives from a genre's albums and songs. */
object GenreInsights {
    data class TopArtist(val id: String, val name: String, val albumCount: Int) {
        /** Navidrome's artist cover id is "ar-" + the artist id; the avatar falls back to initials if there is no image. */
        val coverArt: String get() = "ar-$id"
    }

    /** Artists with the most albums in the genre (ties A-Z), at most [n]. */
    fun topArtists(albums: List<Album>, n: Int = 10): List<TopArtist> =
        albums.filter { it.artistId != null && !it.artist.isNullOrBlank() }
            .groupBy { it.artistId!! }
            .map { (id, list) -> TopArtist(id, list.first().artist!!, list.size) }
            .sortedWith(compareBy({ -it.albumCount }, { it.name.lowercase() }))
            .take(n)

    /** The genre's songs you played most, most plays first; never-played songs are left out. */
    fun mostPlayed(songs: List<Song>, n: Int = 10): List<Song> =
        songs.filter { (it.playCount ?: 0) > 0 }.sortedByDescending { it.playCount ?: 0 }.take(n)
}
