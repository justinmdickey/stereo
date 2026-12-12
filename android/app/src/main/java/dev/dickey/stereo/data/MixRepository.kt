package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Song
import dev.dickey.stereo.api.SubsonicClient
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import java.time.LocalDate
import java.util.concurrent.ConcurrentHashMap

enum class MixIcon { REDISCOVER, DEEP_CUTS, NEW, REPEAT, TIME, GENRE }

/** What a mix tile needs, known without fetching the mix's songs. [number] is set for Daily Mixes, [tag] is their genre. */
data class MixInfo(
    val id: String,
    val name: String,
    val description: String,
    val swatch: Swatch,
    val icon: MixIcon? = null,
    val number: Int? = null,
    val tag: String? = null,
)

/** A genre tag as a tile label: "hip hop" -> "Hip Hop". Words that already have capitals ("R&B", "DnB") are left alone. */
fun genreTitle(tag: String?): String =
    tag.orEmpty().trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ") { w ->
        if (w == w.lowercase()) w.replaceFirstChar { it.uppercase() } else w
    }

data class Mix(val info: MixInfo, val songs: List<MixSong>) {
    val durationSec: Int get() = songs.sumOf { it.song.duration ?: 0 }
}

/**
 * Builds the mixes from the OpenSubsonic endpoints and keeps them for the day (and the account), so a mix does not
 * reshuffle every time it is opened. Source data (the frequent album list, each album's songs) is fetched once and shared
 * by all mixes; album fetches run in parallel, six at a time. "New mix" bumps the seed for that mix only.
 */
class MixRepository(
    private val client: () -> SubsonicClient?,
    private val account: () -> String,
    private val today: () -> Long = { LocalDate.now().toEpochDay() },
    private val now: () -> Long = { System.currentTimeMillis() },
    /** The server's cleaned genres (disk cache, else a quick refresh); null = merge tags locally instead. */
    private val genreStore: suspend () -> GenreStore? = { null },
) {
    private var day = Long.MIN_VALUE
    private var owner = ""
    private val mixes = ConcurrentHashMap<String, Mix>()
    private val regen = ConcurrentHashMap<String, Int>()
    private val albumSongs = ConcurrentHashMap<String, List<Song>>()
    @Volatile private var frequentCache: List<Album>? = null
    @Volatile private var catalogCache: List<MixInfo>? = null
    @Volatile private var dailyCache: List<DailyPick>? = null
    private val fetchPermits = Semaphore(6)

    private val _built = MutableStateFlow<Map<String, Mix>>(emptyMap())
    /** Mixes built so far today, so the Mixes page can show a song count once a mix has been opened. */
    val built: StateFlow<Map<String, Mix>> = _built.asStateFlow()

    @Synchronized
    private fun checkFresh() {
        val d = today(); val a = account()
        if (d != day || a != owner) {
            day = d; owner = a
            mixes.clear(); regen.clear(); albumSongs.clear(); frequentCache = null; catalogCache = null; dailyCache = null
            _built.value = emptyMap()
        }
    }

    private fun api() = client() ?: error("Not signed in")

    private fun seedFor(id: String) = MixRecipes.seed(day, id, regen[id] ?: 0)

    private suspend fun frequent(): List<Album> =
        frequentCache ?: api().getAlbumList2("frequent", 40).album.also { frequentCache = it }

    /** Songs of the given albums (getAlbum each, cached). An album that fails to load is skipped. */
    private suspend fun songsOf(albums: List<Album>): List<Song> = coroutineScope {
        albums.distinctBy { it.id }.map { a ->
            async {
                albumSongs[a.id] ?: try {
                    fetchPermits.withPermit { api().getAlbum(a.id).song }.also { albumSongs[a.id] = it }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    emptyList()
                }
            }
        }.awaitAll().flatten()
    }

    /** The day's Daily Mix genres, picked once (see [DailyGenres]) so every mix and tile agrees. */
    private suspend fun dailyPicks(): List<DailyPick> {
        dailyCache?.let { return it }
        val history = frequent().map { it.genre.orEmpty() }
        val library = runCatching { api().getGenres() }.getOrDefault(emptyList())
        val store = runCatching { genreStore() }.getOrNull()
        return DailyGenres.pick(history, library, store, MixRecipes.seed(day, "daily", 0)).also { dailyCache = it }
    }

    /** The tiles for Home and the Mixes page. Costs one album-list call (shared with building the mixes). */
    suspend fun catalog(): List<MixInfo> {
        checkFresh()
        catalogCache?.let { return it }
        val picks = dailyPicks()
        val year = MixRecipes.pickYear(frequent(), seedFor("time"))
        val list = picks.mapIndexed { i, p -> dailyInfo(i + 1, p.label) } + smartInfos(year)
        return list.also { catalogCache = it }
    }

    suspend fun mix(id: String): Mix {
        checkFresh()
        mixes[id]?.let { return it }
        val built = build(id)
        mixes[id] = built
        _built.value = mixes.toMap()
        return built
    }

    /** "New mix": the same recipe with a new seed. */
    fun regenerate(id: String) {
        checkFresh()
        regen.merge(id, 1, Int::plus)
        mixes.remove(id)
        catalogCache = null
        _built.value = mixes.toMap()
    }

    private suspend fun build(id: String): Mix {
        val api = api()
        val seed = seedFor(id)
        val freq = frequent()
        return when {
            id == "rediscover" -> coroutineScope {
                val starred = async { api.getStarred2().song }
                val songs = async { songsOf(freq.shuffled(kotlin.random.Random(seed)).take(12)) }
                Mix(smartInfos(null).first { it.id == id }, MixRecipes.rediscover(starred.await(), songs.await(), now(), seed))
            }
            id == "deepcuts" -> {
                val artistIds = freq.mapNotNull { it.artistId }.distinct().take(6)
                val albums = coroutineScope { artistIds.map { async { runCatching { api.getArtist(it).album }.getOrDefault(emptyList()) } }.awaitAll() }.flatten()
                val songs = songsOf(albums.shuffled(kotlin.random.Random(seed)).take(10))
                Mix(smartInfos(null).first { it.id == id }, MixRecipes.deepCuts(songs, seed))
            }
            id == "newtoyou" -> {
                val newest = api.getAlbumList2("newest", 30).album
                val songs = songsOf(newest.shuffled(kotlin.random.Random(seed)).take(12))
                Mix(smartInfos(null).first { it.id == id }, MixRecipes.newToYou(songs, seed))
            }
            id == "onrepeat" -> coroutineScope {
                val recent = api.getAlbumList2("recent", 20).album
                val songs = songsOf(freq.take(10) + recent.take(6))
                Mix(smartInfos(null).first { it.id == id }, MixRecipes.onRepeat(songs, seed))
            }
            id == "time" -> {
                val year = MixRecipes.pickYear(freq, seed)
                val info = smartInfos(year).first { it.id == id }
                if (year == null) Mix(info, emptyList())
                else {
                    val albums = api.getAlbumList2("byYear", 30, fromYear = year, toYear = year).album
                    Mix(info, MixRecipes.timeMachine(songsOf(albums.shuffled(kotlin.random.Random(seed)).take(10)), year, seed))
                }
            }
            id.startsWith("daily") -> {
                val n = id.removePrefix("daily").toIntOrNull() ?: error("Unknown mix")
                val pick = dailyPicks().getOrNull(n - 1) ?: error("Not enough genres yet")
                genreMix(dailyInfo(n, pick.label), pick.label, pick.tags, freq, seed)
            }
            id.startsWith("genre:") -> {
                val genre = id.removePrefix("genre:")
                genreMix(genreInfo(genre), genre, listOf(genre), freq, seed)
            }
            else -> error("Unknown mix")
        }
    }

    /** A mix over every raw tag of a genre ([tags], biggest first; at most [MAX_TAGS] are asked for). */
    private suspend fun genreMix(info: MixInfo, genre: String, tags: List<String>, freq: List<Album>, seed: Long): Mix = coroutineScope {
        val asked = tags.ifEmpty { listOf(genre) }.take(MAX_TAGS)
        val random = async {
            asked.map { t -> async { runCatching { api().getRandomSongs(maxOf(20, 60 / asked.size), genre = t) }.getOrDefault(emptyList()) } }
                .awaitAll().flatten().distinctBy { it.id }
        }
        val mine = async {
            val have = asked.map { it.lowercase() }.toSet()
            songsOf(freq.filter { it.genre?.trim()?.lowercase() in have }.shuffled(kotlin.random.Random(seed)).take(4))
        }
        val own = mine.await()
        val rnd = random.await()
        // A genre with no songs at all is a failure, not an empty mix.
        if (own.isEmpty() && rnd.isEmpty()) error("No songs found for $genre")
        Mix(info, MixRecipes.genreMix(genre, rnd, own, seed))
    }

    companion object {
        private const val MAX_TAGS = 4
        /** Six Daily Mix colours; the first three are the original ones. */
        private val dailySwatches = intArrayOf(0, 6, 5, 4, 7, 8)

        fun dailyInfo(n: Int, genre: String) = MixInfo(
            id = "daily$n", name = "Daily Mix $n", description = "Built around $genre, from your library and what you play.",
            swatch = Swatches.palette[dailySwatches[(n - 1) % dailySwatches.size]], number = n, tag = genre,
        )

        fun genreInfo(genre: String) = MixInfo(
            id = "genre:$genre", name = "$genre mix", description = "A blend of $genre from your library, with some of your own favourites.",
            swatch = Swatches.forKey(genre), icon = MixIcon.GENRE, tag = genre,
        )

        fun smartInfos(year: Int?) = listOf(
            MixInfo("rediscover", "Rediscover", "Songs you starred or played a lot, then drifted away from.", Swatch(0xFF2E2410, 0xFF5C4818), MixIcon.REDISCOVER),
            MixInfo("deepcuts", "Deep cuts", "Never-played songs by artists you love.", Swatch(0xFF26182B, 0xFF4A2E52), MixIcon.DEEP_CUTS),
            MixInfo("newtoyou", "New to you", "Recently added songs you have not played yet.", Swatch(0xFF14262A, 0xFF285058), MixIcon.NEW),
            MixInfo("onrepeat", "On repeat", "Your most played songs lately.", Swatch(0xFF2A1616, 0xFF5E2C2C), MixIcon.REPEAT),
            MixInfo("time", if (year != null) "Time machine · $year" else "Time machine", "What you were into back then.", Swatch(0xFF1C1C2E, 0xFF383862), MixIcon.TIME),
        )
    }
}
