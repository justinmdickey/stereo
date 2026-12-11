package dev.dickey.stereo.download

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Playlist
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.withContext
import kotlinx.coroutines.Dispatchers
import java.io.File
import java.util.concurrent.TimeUnit

/** Pins, the downloaded-song index and the sync work, in one place for the UI, the player and the worker. */
class DownloadRepository(
    context: Context,
    scope: CoroutineScope,
    val dao: DownloadDao,
    val prefs: DownloadPrefs,
    /** App-specific storage: needs no permission and goes away with the app. */
    val dir: File,
) {
    private val work = WorkManager.getInstance(context)
    val offline = OfflineLibrary(dao)

    val progress: StateFlow<List<PinProgress>> = dao.observeProgress().stateIn(scope, SharingStarted.Eagerly, emptyList())
    val stats: StateFlow<DownloadStats> = dao.observeStats().stateIn(scope, SharingStarted.Eagerly, DownloadStats())
    private val paths: StateFlow<Map<String, String>> =
        dao.observeSongPaths().map { rows -> rows.associate { it.songId to it.path } }.stateIn(scope, SharingStarted.Eagerly, emptyMap())

    /** Ids of songs on the phone, for the row markers. */
    val songIds: StateFlow<Set<String>> = paths.map { it.keys }.stateIn(scope, SharingStarted.Eagerly, emptySet())

    /** Where a downloaded song's file is, or null. In memory, so the player can ask on the main thread. */
    fun localPath(songId: String): String? = paths.value[songId]

    fun freeBytes(): Long = dir.apply { mkdirs() }.usableSpace

    suspend fun togglePlaylist(p: Playlist) = toggle(Pin(Pin.PLAYLIST, p.id, p.name, p.coverArt))
    /** The playlist is gone from the server: drop its pin (and the files only it needed). No-op when it was not pinned. */
    suspend fun forgetPlaylist(id: String) {
        if (dao.pin(Pin.PLAYLIST, id) == null) return
        dao.unpin(Pin.PLAYLIST, id)
        if (dao.pins().isEmpty()) work.cancelUniqueWork(WORK_NAME) else schedule(replace = true)
        removeOrphans()
    }

    suspend fun toggleAlbum(a: Album) = toggle(Pin(Pin.ALBUM, a.id, a.name, a.artId, a.artist, a.year))

    /** Pins when not pinned, otherwise unpins (which also cancels a download in progress) and deletes files nothing else needs. */
    private suspend fun toggle(pin: Pin) {
        if (dao.pin(pin.kind, pin.refId) != null) {
            dao.unpin(pin.kind, pin.refId)
            // Stop a running sync that may still be fetching this pin's songs, and restart it for the pins that remain.
            if (dao.pins().isEmpty()) work.cancelUniqueWork(WORK_NAME) else schedule(replace = true)
            removeOrphans()
        } else {
            dao.upsertPin(pin)
            schedule(replace = true)
        }
    }

    /** Deletes the file and row of every song no pin references. Safe to call any time. */
    suspend fun removeOrphans() = withContext(Dispatchers.IO) {
        val all = dao.songs()
        val orphans = DownloadPolicy.orphans(all.map { it.songId }, dao.referencedSongIds())
        all.filter { it.songId in orphans }.forEach { File(it.path).delete() }
        orphans.chunked(500).forEach { dao.deleteSongs(it) }
    }

    suspend fun removeAll() = withContext(Dispatchers.IO) {
        work.cancelUniqueWork(WORK_NAME)
        dao.clearAll()
        dir.listFiles()?.forEach { it.delete() }
    }

    /** App open: pick up songs added on the server to pinned playlists. */
    suspend fun syncOnOpen() { if (dao.pins().isNotEmpty()) schedule(replace = false) }

    suspend fun setMobileData(on: Boolean) {
        prefs.setMobileData(on)
        if (dao.pins().isNotEmpty()) schedule(replace = true)
    }

    private suspend fun schedule(replace: Boolean) {
        val network = if (prefs.mobileData()) NetworkType.CONNECTED else NetworkType.UNMETERED
        val request = OneTimeWorkRequestBuilder<DownloadWorker>()
            .setConstraints(Constraints.Builder().setRequiredNetworkType(network).build())
            .setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
            .build()
        work.enqueueUniqueWork(WORK_NAME, if (replace) ExistingWorkPolicy.REPLACE else ExistingWorkPolicy.KEEP, request)
    }

    companion object { const val WORK_NAME = "downloads-sync" }
}
