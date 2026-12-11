package dev.dickey.stereo.playback

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.File
import java.nio.file.Files

class QueueStoreTest {
    private val dir = Files.createTempDirectory("queue").toFile()
    private val file = File(dir, "playback/queue.json")
    private val queue = SavedQueue(
        account = "https://music|justin",
        entries = listOf(SavedEntry("s1", "One", "A", album = "Al", coverArt = "c1", suffix = "flac", samplingRate = 44100), SavedEntry("s2", "Two", "A", replayGain = ReplayGain(trackGain = -6.5, trackPeak = 0.98))),
        index = 1, positionMs = 61_000, shuffle = true, repeatMode = 2, sourceKind = "playlist", sourceName = "Road trip",
    )

    @Test fun roundTrips() {
        QueueStore(file).save(queue)
        assertEquals(queue, QueueStore(file).load())
    }

    @Test fun missingOrCorruptIsNull() {
        assertNull(QueueStore(file).load())
        file.parentFile!!.mkdirs(); file.writeText("{not json")
        assertNull(QueueStore(file).load())
    }

    @Test fun clearForgets() {
        val store = QueueStore(file)
        store.save(queue); store.clear()
        assertNull(store.load())
    }

    @Test fun sourceKindsRoundTrip() {
        assertEquals(PlaySource.Playlist("Road trip"), playSource(PlaySource.Playlist("Road trip").kind(), "Road trip"))
        assertEquals(PlaySource.Search, playSource(PlaySource.Search.kind(), null))
        assertEquals(PlaySource.Mix("Rediscover"), playSource(PlaySource.Mix("Rediscover").kind(), "Rediscover"))
        assertEquals("mix", PlaySource.Mix("x").kind())
        assertEquals("Rediscover", PlaySource.Mix("Rediscover").savedName())
        assertEquals("Road trip", PlaySource.Playlist("Road trip").savedName())
        assertNull(PlaySource.Search.savedName())
        assertEquals(PlaySource.Artist("Muse"), playSource(PlaySource.Artist("Muse").kind(), "Muse"))
        assertEquals("Muse", PlaySource.Artist("Muse").savedName())
        assertEquals(PlaySource.Album, playSource("anything", null))
    }
}
