package dev.dickey.stereo.ui.components

import android.content.Context
import android.widget.Toast
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import dev.dickey.stereo.AppContainer
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.api.Song
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.QueueMapper
import dev.dickey.stereo.data.shouldStar
import dev.dickey.stereo.playback.PlaySource
import dev.dickey.stereo.playback.QueueOps
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/**
 * "Play next" / "Add to queue" for songs, albums, artists and playlists. Runs on [AppContainer.uiScope] (Main), because
 * the MediaController must be driven from the main thread and the menu closes before a slow fetch finishes.
 */
class QueueActions(private val container: AppContainer, private val context: Context) {
    /** Songs already in hand. */
    fun songs(songs: List<Song>, next: Boolean, fallbackCover: String? = null) {
        container.uiScope.launch { run(next) { songs.takeIf { it.isNotEmpty() }?.let { enqueue(it, next, fallbackCover) } } }
    }

    /** Songs fetched when the item is picked (an album, an artist, several albums). */
    fun fetched(next: Boolean, fallbackCover: String? = null, fetch: suspend () -> List<Song>) {
        container.uiScope.launch { run(next) { enqueue(fetch(), next, fallbackCover) } }
    }

    /** Selected ids, in pick order; [known] saves a server call for the ones the screen already has. */
    fun ids(ids: List<String>, known: List<Song>, next: Boolean) {
        val byId = known.associateBy { it.id }
        fetched(next) {
            val client = container.requireClient()
            coroutineScope { ids.map { id -> async { byId[id] ?: client.getSong(id) } }.awaitAll() }
        }
    }

    /**
     * Play (or shuffle) songs fetched when the item is picked: an album, an artist, several of either. [shuffle] null follows the
     * standing choice, like the big Play button. Songs are fetched concurrently by the caller's [fetch].
     */
    fun playFetched(shuffle: Boolean?, cover: String? = null, source: PlaySource = PlaySource.Album, fetch: suspend () -> List<Song>) {
        container.uiScope.launch {
            try {
                val client = container.requireClient()
                val entries = QueueMapper.entries(fetch(), cover, client)
                when {
                    entries.isEmpty() -> Toast.makeText(context, "Nothing to play", Toast.LENGTH_SHORT).show()
                    shuffle == null -> container.playback.playAll(entries, source)
                    else -> container.playback.play(entries, if (shuffle) entries.indices.random() else 0, shuffle, source)
                }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                Toast.makeText(context, AuthRepository.describe(e), Toast.LENGTH_SHORT).show()
            }
        }
    }

    /** "Start radio" for an artist, album or playlist ([type] "artist", "album" or "playlist"). */
    fun startRadio(type: String, id: String) {
        val starting = Toast.makeText(context, "Starting radio…", Toast.LENGTH_SHORT)
        starting.show()
        container.uiScope.launch {
            val text = when (val r = container.radio.startSeeded(dev.dickey.stereo.radio.RadioSeed(type, id))) {
                dev.dickey.stereo.radio.SeedOutcome.Started -> null
                dev.dickey.stereo.radio.SeedOutcome.NothingToBuild -> "Nothing to build a radio from"
                is dev.dickey.stereo.radio.SeedOutcome.Failed -> "Couldn't start radio: ${r.message}"
            }
            starting.cancel() // so a quick failure is not queued behind it
            if (text != null) Toast.makeText(context, text, Toast.LENGTH_SHORT).show()
        }
    }

    /**
     * Favourite (or un-favourite) albums or artists: all of them unless they all already are ([shouldStar]). [items] are
     * (id, favourite now). The heart state shows at once in [StarState]; a server refusal puts it back with a message.
     */
    fun favourite(kind: StarKind, items: List<Pair<String, Boolean>>) {
        val on = shouldStar(items.map { it.second })
        val todo = items.filter { it.second != on }.map { it.first }
        todo.forEach { StarState.overrides[it] = on }
        val noun = kind.noun
        val n = items.size
        Toast.makeText(
            context,
            (if (on) "Added $n $noun${if (n == 1) "" else "s"} to favourites" else "Removed $n $noun${if (n == 1) "" else "s"} from favourites"),
            Toast.LENGTH_SHORT,
        ).show()
        container.uiScope.launch {
            try {
                val client = container.requireClient()
                coroutineScope { todo.map { id -> async { client.setStarred(kind.param, id, on) } }.awaitAll() }
            } catch (e: Exception) {
                if (e is CancellationException) throw e
                todo.forEach { StarState.overrides[it] = !on }
                Toast.makeText(context, AuthRepository.describe(e), Toast.LENGTH_SHORT).show()
            }
        }
    }

    private fun enqueue(songs: List<Song>, next: Boolean, cover: String?): Pair<Int, dev.dickey.stereo.playback.EnqueueResult>? {
        if (songs.isEmpty()) return null
        val client = container.client() ?: return null
        val entries = QueueMapper.entries(songs, cover, client)
        return entries.size to container.playback.enqueue(entries, next)
    }

    private suspend fun run(next: Boolean, block: suspend () -> Pair<Int, dev.dickey.stereo.playback.EnqueueResult>?) {
        val text = try {
            block()?.let { (n, result) -> QueueOps.message(result, n, next) } ?: "Nothing to add"
        } catch (e: Exception) {
            if (e is CancellationException) throw e
            AuthRepository.describe(e)
        }
        Toast.makeText(context, text, Toast.LENGTH_SHORT).show()
    }
}

@Composable
fun rememberQueueActions(): QueueActions {
    val container = LocalContainer.current
    val context = LocalContext.current
    return remember(container, context) { QueueActions(container, context) }
}

/** The two menu entries, for use inside a DropdownMenu. */
@Composable
fun QueueMenuItems(onDone: () -> Unit, onQueue: (next: Boolean) -> Unit) {
    DropdownMenuItem(text = { Text("Play next") }, onClick = { onDone(); onQueue(true) })
    DropdownMenuItem(text = { Text("Add to queue") }, onClick = { onDone(); onQueue(false) })
}

/** Albums and artists whose favourite state changed this session; list rows hold stale copies. */
object StarState {
    val overrides = androidx.compose.runtime.mutableStateMapOf<String, Boolean>()
    fun isStarred(id: String, listed: Boolean): Boolean = overrides[id] ?: listed
}

enum class StarKind(val param: String, val noun: String) { Song("id", "song"), Album("albumId", "album"), Artist("artistId", "artist") }
