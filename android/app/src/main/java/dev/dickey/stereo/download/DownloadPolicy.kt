package dev.dickey.stereo.download

import java.io.File

/** What a pin looks like in the UI. */
sealed interface PinStatus {
    data object None : PinStatus
    /** Waiting for the track list or still fetching files. [total] is 0 until the list is known. */
    data class Syncing(val have: Int, val total: Int) : PinStatus
    data object Done : PinStatus
}

/** The pure rules of the download feature (no Android, no I/O) so they can be unit-tested. */
object DownloadPolicy {
    /** Downloaded songs that no pin references any more: these (and only these) get deleted. */
    fun orphans(downloaded: Collection<String>, referenced: Collection<String>): Set<String> =
        downloaded.toSet() - referenced.toSet()

    /** Wanted songs that are not on the phone yet, in wanted order, each once. */
    fun missing(wanted: Collection<String>, downloaded: Set<String>): List<String> =
        wanted.distinct().filter { it !in downloaded }

    fun status(p: PinProgress?): PinStatus = when {
        p == null -> PinStatus.None
        p.syncedAt == 0L || p.have < p.total -> PinStatus.Syncing(p.have, p.total)
        else -> PinStatus.Done
    }

    fun statusOf(all: List<PinProgress>, kind: String, id: String): PinStatus =
        status(all.firstOrNull { it.kind == kind && it.refId == id })

    /** File name for a song's audio, safe on any filesystem. */
    fun fileName(songId: String, suffix: String?): String {
        val ext = suffix?.lowercase()?.takeIf { it.matches(Regex("[a-z0-9]{1,5}")) } ?: "audio"
        return songId.replace(Regex("[^A-Za-z0-9_-]"), "_") + "." + ext
    }

    /** "6.2 GB", "412 MB", "0 B" (decimal units, like Android's storage screen). */
    fun bytes(n: Long): String = when {
        n >= 1_000_000_000 -> "%.1f GB".format(n / 1e9)
        n >= 1_000_000 -> "%d MB".format(n / 1_000_000)
        n >= 1_000 -> "%d KB".format(n / 1_000)
        else -> "$n B"
    }

    /** Share of the storage card's bar that is filled. */
    fun usedFraction(used: Long, free: Long): Float = if (used <= 0) 0f else (used.toDouble() / (used + free.coerceAtLeast(0))).toFloat().coerceIn(0f, 1f)
}

/** Local file or network stream: decided once, where queue items are built, so every screen benefits. */
object PlaybackSource {
    data class Choice(val uri: String, val local: Boolean)

    fun choose(streamUrl: String, localPath: String?, exists: (String) -> Boolean = { File(it).isFile }): Choice =
        if (localPath != null && exists(localPath)) Choice(File(localPath).toURI().toString(), true) else Choice(streamUrl, false)
}
