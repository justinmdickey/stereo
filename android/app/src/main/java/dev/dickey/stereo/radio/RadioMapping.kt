package dev.dickey.stereo.radio

import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.data.QueueEntry

/** Maps a radio playlist item to a queue entry. Song items are streamed via [client] (like [SavedEntry.toEntry]);
 * DJ items use [djUrl] and get a "dj:"-prefixed id so they're never scrobbled. A DJ item without audio_url maps to null. */
fun RadioItem.toQueueEntry(client: SubsonicClient, djUrl: (String) -> String): QueueEntry? {
    if (isDj) {
        val audio = audio_url ?: return null
        return QueueEntry(
            id = "dj:$id",
            title = "DJ break",
            artist = "Stereo FM",
            album = null,
            coverArt = null,
            durationSec = null,
            streamUrl = djUrl(audio),
            artworkUrl = null,
        )
    }
    return QueueEntry(
        id = id,
        title = title.orEmpty(),
        artist = artist.orEmpty(),
        album = album,
        coverArt = coverArt,
        durationSec = durationSec,
        streamUrl = client.streamUrl(id),
        artworkUrl = coverArt?.let { client.coverArtUrl(it, 512) },
    )
}

/** True when the queue runs out soon enough that radio should fetch the next batch (fewer than 3 upcoming tracks). */
fun shouldFetchMore(queueSize: Int, currentIndex: Int): Boolean = queueSize - currentIndex - 1 <= 2