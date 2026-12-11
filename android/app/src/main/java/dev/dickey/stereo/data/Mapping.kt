package dev.dickey.stereo.data

import dev.dickey.stereo.api.Album
import dev.dickey.stereo.api.Artist
import dev.dickey.stereo.api.ArtistIndex
import dev.dickey.stereo.api.Song
import dev.dickey.stereo.api.SubsonicClient

/** Everything the player needs to know about one track, with the URLs already resolved (pure, so it is unit-testable). */
data class QueueEntry(
    val id: String,
    val title: String,
    val artist: String,
    val album: String?,
    val coverArt: String?,
    val durationSec: Int?,
    val streamUrl: String,
    val artworkUrl: String?,
    val albumId: String? = null,
    val suffix: String? = null,
    val samplingRate: Int? = null,
    val starred: Boolean = false,
    val artistId: String? = null,
    /** Bit rate of the original file in kbit/s (decides whether a lower streaming quality transcodes it). */
    val bitRate: Int? = null,
    /** The server's ReplayGain values for the song (steady loudness); null for radio and untagged songs. */
    val replayGain: dev.dickey.stereo.playback.ReplayGain? = null,
)

object QueueMapper {
    fun entries(songs: List<Song>, fallbackCover: String?, client: SubsonicClient): List<QueueEntry> =
        songs.map { s ->
            val cover = s.coverArt?.takeIf { it.isNotBlank() } ?: fallbackCover?.takeIf { it.isNotBlank() }
            QueueEntry(
                id = s.id,
                title = s.title?.takeIf { it.isNotBlank() } ?: "Unknown title",
                artist = s.artist?.takeIf { it.isNotBlank() } ?: "Unknown artist",
                album = s.album,
                coverArt = cover,
                durationSec = s.duration,
                streamUrl = client.streamUrl(s.id),
                artworkUrl = cover?.let { client.coverArtUrl(it, 512) },
                albumId = s.albumId,
                suffix = s.suffix,
                samplingRate = s.samplingRate,
                starred = s.starred != null,
                artistId = s.artistId,
                bitRate = s.bitRate,
                replayGain = s.replayGain,
            )
        }
}

/** One A-Z section of the artists list. */
data class ArtistSection(val letter: String, val artists: List<Artist>)

object ArtistSections {
    /** Server indexes are used as sent, but sorted A-Z with non-letters ("#", "[", digits) last, and empty ones dropped. */
    fun from(indexes: List<ArtistIndex>): List<ArtistSection> =
        indexes.filter { it.artist.isNotEmpty() }
            .map { ArtistSection(it.name, it.artist.sortedBy { a -> a.name.lowercase() }) }
            .sortedWith(compareBy({ !it.letter.first().isLetter() }, { it.letter.lowercase() }))

    fun initial(name: String): String =
        name.trim().firstOrNull { it.isLetterOrDigit() }?.uppercaseChar()?.toString() ?: "#"
}

/** What an album tile shows under its cover. */
fun Album.subtitle(): String = listOfNotNull(artist, year?.takeIf { it > 0 }?.toString()).joinToString(" · ")

/** "FLAC · 44.1 kHz · 1,012 kbps" from what the server reports; any part may be missing. */
fun formatQuality(suffix: String?, samplingRate: Int?, bitRate: Int? = null): String {
    val parts = buildList {
        if (!suffix.isNullOrBlank()) add(suffix.uppercase(java.util.Locale.US))
        if (samplingRate != null && samplingRate > 0) {
            add(if (samplingRate % 1000 == 0) "${samplingRate / 1000} kHz" else String.format(java.util.Locale.US, "%.1f kHz", samplingRate / 1000.0))
        }
        if (bitRate != null && bitRate > 0) add(String.format(java.util.Locale.US, "%,d kbps", bitRate))
    }
    return parts.joinToString(" · ")
}

object TimeFormat {
    /** 0 -> "0:00", 65_000 -> "1:05", 3_725_000 -> "1:02:05". Negative or unknown counts as 0. */
    fun clock(millis: Long): String {
        val total = (millis.coerceAtLeast(0) / 1000)
        val h = total / 3600
        val m = (total % 3600) / 60
        val s = total % 60
        return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
    }

    fun progress(positionMs: Long, durationMs: Long): Float =
        if (durationMs <= 0) 0f else (positionMs.toFloat() / durationMs).coerceIn(0f, 1f)
}
