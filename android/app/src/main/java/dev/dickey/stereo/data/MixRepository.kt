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
) {
    private var day = Long.MIN_VALUE
    private var owner = ""
    private val mixes = ConcurrentHashMap<String, Mix>()
    private val regen = ConcurrentHashMap<String, Int>()
    private val albumSongs = ConcurrentHashMap<String, List<Song>>()
    @Volatile private var frequentCache: List<Album>? = null
    @Volatile private var catalogCache: List<MixInfo>? = null
    private val fetchPermits = Semaphore(6)

    private val _built = MutableStateFlow<Map<String, Mix>>(emptyMap())
    /** Mixes built so far today, so the Mixes page can show a song count once a mix has been opened. */
    val built: StateFlow<Map<String, Mix>> = _built.asStateFlow()

    @Synchronized
    private fun checkFresh() {
        val d = today(); val a = account()
        if (d != day || a != owner) {
            day = d; owner = a
            mixes.clear(); regen.clear(); albumSongs.clear(); frequentCache = null; catalogCache = null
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

    private suspend fun dailyGenres(): List<String> {
        val fromHistory = MixRecipes.topGenres(frequent(), 3)
        if (fromHistory.size >= 3) return fromHistory
        // Thin history: fill up with the library's biggest genres.
        val extra = runCatching { api().getGenres().sortedByDescending { it.songCount }.map { it.value } }.getOrDefault(emptyList())
        return (fromHistory + extra.filter { g -> fromHistory.none { it.equals(g, true) } }).take(3)
    }

    /** The tiles for Home and the Mixes page. Costs one album-list call (shared with building the mixes). */
    suspend fun catalog(): List<MixInfo> {
        checkFresh()
        catalogCache?.let { return it }
        val genres = dailyGenres()
        val year = MixRecipes.pickYear(frequent(), seedFor("time"))
        val list = genres.mapIndexed { i, g -> dailyInfo(i + 1, g) } + smartInfos(year)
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
                val genre = dailyGenres().getOrNull(n - 1) ?: error("Not enough genres yet")
                genreMix(dailyInfo(n, genre), genre, freq, seed)
            }
            id.startsWith("genre:") -> {
                val genre = id.removePrefix("genre:")
                genreMix(genreInfo(genre), genre, freq, seed)
            }
            else -> error("Unknown mix")
        }
    }

    private suspend fun genreMix(info: MixInfo, genre: String, freq: List<Album>, seed: Long): Mix = coroutineScope {
        val random = async { runCatching { api().getRandomSongs(60, genre = genre) }.getOrDefault(emptyList()) }
        val mine = async {
            songsOf(freq.filter { it.genre.equals(genre, true) }.shuffled(kotlin.random.Random(seed)).take(4))
        }
        val own = mine.await()
        val rnd = random.await()
        // A genre with no songs at all is a failure, not an empty mix.
        if (own.isEmpty() && rnd.isEmpty()) error("No songs found for $genre")
        Mix(info, MixRecipes.genreMix(genre, rnd, own, seed))
    }

    companion object {
        fun dailyInfo(n: Int, genre: String) = MixInfo(
            id = "daily$n", name = "Daily Mix $n", description = "Built around $genre, from your library and what you play.",
            swatch = Swatches.palette[intArrayOf(0, 6, 5)[(n - 1) % 3]], number = n, tag = genre,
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
