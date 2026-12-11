package dev.dickey.stereo.download

import dev.dickey.stereo.api.Song
import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.api.SubsonicException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.FileOutputStream
import java.io.IOException

/**
 * One sync pass: refresh every pin's track list from the server, download what is missing (to a .part file, renamed when
 * complete), and delete songs no pin needs. Returns true when everything succeeded; false means "try again later".
 */
class DownloadSync(
    private val repo: DownloadRepository,
    private val client: SubsonicClient,
    private val http: OkHttpClient,
    private val onProgress: (done: Int, total: Int, title: String) -> Unit,
    private val prefetchCover: suspend (coverArt: String, sizePx: Int) -> Unit,
) {
    private val dao = repo.dao
    private val dir = repo.dir

    suspend fun run(): Boolean {
        dir.mkdirs()
        dir.listFiles()?.filter { it.name.endsWith(".part") }?.forEach { it.delete() }
        var complete = true
        val wanted = LinkedHashMap<String, Song>()
        for (pin in dao.pins()) {
            try {
                val songs = refresh(pin)
                songs.forEach { wanted.putIfAbsent(it.id, it) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: SubsonicException) {
                if (e.code == NOT_FOUND) dao.unpin(pin.kind, pin.refId) else complete = false
            } catch (e: Exception) {
                complete = false
            }
        }
        // A row whose file vanished (cleared storage) is forgotten so the song downloads again.
        val have = dao.songs().filter { File(it.path).isFile }.map { it.songId }.toSet()
        dao.songs().filter { it.songId !in have }.map { it.songId }.takeIf { it.isNotEmpty() }?.let { dao.deleteSongs(it) }

        val todo = DownloadPolicy.missing(wanted.keys, have)
        todo.forEachIndexed { i, id ->
            val song = wanted.getValue(id)
            onProgress(i, todo.size, song.title ?: "Unknown title")
            if (!download(song)) complete = false
        }
        repo.removeOrphans()
        return complete
    }

    /** Stores the pin's current name and tracks, and returns its songs. */
    private suspend fun refresh(pin: Pin): List<Song> {
        val (fresh, songs) = when (pin.kind) {
            Pin.PLAYLIST -> client.getPlaylist(pin.refId).let { pin.copy(name = it.name, coverArt = it.coverArt) to it.entry }
            else -> client.getAlbum(pin.refId).let { pin.copy(name = it.name, coverArt = it.artId, artist = it.artist, year = it.year) to it.song }
        }
        val withCover = songs.map { if (it.coverArt == null && fresh.coverArt != null) it.copy(coverArt = fresh.coverArt) else it }
        dao.replaceTracks(fresh.copy(syncedAt = System.currentTimeMillis()), withCover.map { it.id })
        fresh.coverArt?.let { runCatching { prefetchCover(it, 200); prefetchCover(it, 800) } }
        return withCover
    }

    private suspend fun download(song: Song): Boolean = withContext(Dispatchers.IO) {
        val name = DownloadPolicy.fileName(song.id, song.suffix)
        val target = File(dir, name)
        val part = File(dir, "$name.part")
        try {
            http.newCall(Request.Builder().url(client.streamUrl(song.id, raw = true)).build()).execute().use { r ->
                val type = r.header("Content-Type").orEmpty()
                // An API error comes back as 200 + JSON/XML; never save that as music.
                if (!r.isSuccessful || type.contains("json") || type.contains("xml") || type.startsWith("text")) return@withContext false
                val expected = r.body.contentLength()
                val source = r.body.source()
                val buf = ByteArray(64 * 1024)
                FileOutputStream(part).use { out ->
                    while (true) {
                        val n = source.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        currentCoroutineContext().ensureActive()
                    }
                }
                if (expected >= 0 && part.length() != expected) { part.delete(); return@withContext false }
            }
            if (!part.renameTo(target)) { part.delete(); return@withContext false }
            dao.upsertSong(
                DownloadedSong(
                    songId = song.id, path = target.absolutePath, bytes = target.length(),
                    title = song.title?.takeIf { it.isNotBlank() } ?: "Unknown title",
                    artist = song.artist?.takeIf { it.isNotBlank() } ?: "Unknown artist",
                    album = song.album, coverArt = song.coverArt, durationSec = song.duration,
                ),
            )
            song.coverArt?.let { runCatching { prefetchCover(it, 150) } }
            true
        } catch (e: CancellationException) {
            part.delete(); throw e
        } catch (e: IOException) {
            part.delete(); false
        }
    }

    private companion object { const val NOT_FOUND = 70 } // Subsonic "data not found"
}
