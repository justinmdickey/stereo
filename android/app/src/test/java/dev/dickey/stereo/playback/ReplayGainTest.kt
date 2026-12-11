package dev.dickey.stereo.playback

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.log10
import kotlin.math.pow

/** Port of the tests in linux/src/replaygain.rs: both apps must pick the same gain. */
class ReplayGainTest {
    private fun full() = ReplayGain(trackGain = -6.5, albumGain = -7.2, trackPeak = 0.98, albumPeak = 1.0)
    private fun st(mode: Mode, preamp: Double = 0.0, clip: Boolean = true) = ReplayGainSettings(mode, preamp, clip)
    private fun compute(s: ReplayGainSettings, inOrder: Boolean, server: ReplayGain?, tags: TagGain? = null) = ReplayGainRules.compute(s, inOrder, server, tags)
    private fun close(a: Double, b: Double) = kotlin.math.abs(a - b) < 1e-9

    @Test fun defaultsAreTrackZeroClippingOn() {
        val d = ReplayGainSettings()
        assertEquals(Triple(Mode.Off, 0.0, true), Triple(d.mode, d.preampDb, d.preventClipping))
    }

    @Test fun offIsUnityWhateverTheSongSays() {
        assertEquals(Applied.UNITY, compute(st(Mode.Off, 3.0), true, full()))
    }

    @Test fun trackModeUsesTrackGainAndAlbumModeAlbumGainOnlyInOrder() {
        val g = full()
        assertTrue(close(compute(st(Mode.Track), true, g).db, -6.5))
        assertTrue(close(compute(st(Mode.Album), true, g).db, -7.2))
        // album mode, but shuffled or from a mixed list: track gain
        assertTrue(close(compute(st(Mode.Album), false, g).db, -6.5))
    }

    @Test fun aMissingKindFallsBackToTheOther() {
        assertTrue(close(compute(st(Mode.Track), false, ReplayGain(albumGain = -8.0)).db, -8.0))
        assertTrue(close(compute(st(Mode.Album), true, ReplayGain(trackGain = -4.0)).db, -4.0))
    }

    @Test fun preampIsAddedAndClampedToSixDb() {
        val g = ReplayGain(trackGain = -10.0)
        assertTrue(close(compute(st(Mode.Track, 4.0), false, g).db, -6.0))
        assertTrue(close(compute(st(Mode.Track, 99.0), false, g).db, -4.0))
        assertTrue(close(compute(st(Mode.Track, -99.0), false, g).db, -16.0))
    }

    @Test fun baseGainIsAddedToTheServerGain() {
        assertTrue(close(compute(st(Mode.Track), false, ReplayGain(trackGain = -3.0, baseGain = -2.0)).db, -5.0))
    }

    @Test fun clippingPreventionCapsTheGainAtThePeak() {
        // +3 dB on a song peaking at 0.9 would reach 1.27: capped at -20*log10(0.9) = +0.915 dB
        val g = ReplayGain(trackGain = 3.0, trackPeak = 0.9)
        val on = compute(st(Mode.Track), false, g)
        assertTrue(close(on.db, -20.0 * log10(0.9)))
        assertTrue(on.linear() * 0.9 <= 1.0 + 1e-9)
        assertTrue(close(compute(st(Mode.Track, clip = false), false, g).db, 3.0))
        // a gain that already leaves headroom is untouched
        assertTrue(close(compute(st(Mode.Track), true, full()).db, -6.5))
        // a hot peak (1.2) limits the gain, and the preamp counts toward it
        val hot = ReplayGain(trackGain = -1.0, trackPeak = 1.2)
        assertTrue(close(compute(st(Mode.Track, 6.0), false, hot).db, -20.0 * log10(1.2)))
    }

    @Test fun serverBeatsStreamTagsBeatsFallbackBeatsUnity() {
        val tags = TagGain(trackGain = -9.0, trackPeak = 0.5)
        val s = st(Mode.Track)
        val a = compute(s, false, ReplayGain(trackGain = -6.5), tags)
        assertEquals(Origin.Server to -6.5, a.origin to a.db)
        // no server gain: the stream's tags, even when the server sent a fallbackGain
        val fb = ReplayGain(fallbackGain = -4.0)
        val b = compute(s, false, fb, tags)
        assertEquals(Origin.Stream to -9.0, b.origin to b.db)
        // neither: fallbackGain as it is (no preamp)
        val c = compute(st(Mode.Track, 5.0), false, fb)
        assertEquals(Origin.Fallback to -4.0, c.origin to c.db)
        assertEquals(Applied.UNITY, compute(s, false, null))
        assertEquals(Applied.UNITY, compute(s, false, ReplayGain(), TagGain()))
    }

    @Test fun linearFactorAndJunkValues() {
        assertTrue(close(Applied(-6.0, Origin.Server).linear(), 10.0.pow(-0.3)))
        assertTrue(Applied(20.0, Origin.Server).linear() <= 10.0)
        val junk = ReplayGain(trackGain = Double.NaN, trackPeak = -1.0, fallbackGain = Double.POSITIVE_INFINITY)
        assertEquals(Applied.UNITY, compute(ReplayGainSettings(mode = Mode.Track), false, junk))
        // a nonsense peak does not block the gain
        assertTrue(close(compute(ReplayGainSettings(mode = Mode.Track), false, ReplayGain(trackGain = -2.0, trackPeak = 0.0)).db, -2.0))
    }

    @Test fun readsStreamTags() {
        val tg = TagGain.fromPairs(listOf("replaygain_track_gain" to "-5.50 dB", "REPLAYGAIN_TRACK_PEAK" to "0.970000", "REPLAYGAIN_ALBUM_GAIN" to "-6.0 dB"))
        assertEquals(listOf(-5.5, 0.97, -6.0, null), listOf(tg.trackGain, tg.trackPeak, tg.albumGain, tg.albumPeak))
        assertFalse(tg.isEmpty); assertTrue(TagGain().isEmpty)
        val merged = tg.merge(TagGain(albumPeak = 1.0))
        assertEquals(-5.5 to 1.0, merged.trackGain to merged.albumPeak)
        assertTrue(close(compute(ReplayGainSettings(mode = Mode.Track), false, null, tg).db, -5.5))
        assertNull(TagGain.number("n/a"))
        assertEquals(-3.2, TagGain.number("-3,2 dB")!!, 1e-9)
    }

    @Test fun opusR128StandsInForMissingReplayGainTags() {
        // Q7.8: -1280 = -5 dB against -23 LUFS = 0 dB against -18 LUFS
        assertEquals(0.0, TagGain.fromPairs(listOf("R128_TRACK_GAIN" to "-1280")).trackGain!!, 1e-9)
        // an explicit REPLAYGAIN tag wins
        assertEquals(-4.0, TagGain.fromPairs(listOf("R128_TRACK_GAIN" to "-1280", "REPLAYGAIN_TRACK_GAIN" to "-4 dB")).trackGain!!, 1e-9)
    }

    @Test fun opensubsonicJsonParses() {
        val g = Json { ignoreUnknownKeys = true }.decodeFromString(ReplayGain.serializer(), """{"trackGain":-6.5,"albumGain":-7.2,"trackPeak":0.98,"albumPeak":1,"baseGain":0,"fallbackGain":-4}""")
        assertEquals(Triple(-6.5, 1.0, -4.0), Triple(g.trackGain, g.albumPeak, g.fallbackGain))
        assertEquals(g, ReplayGain.fromJson(g.toJson()))
        assertNull(ReplayGain.fromJson("not json"))
    }

    @Test fun albumInOrderNeedsAnAlbumQueueWithoutShuffle() {
        val ids = listOf("a1", "a1", "a1")
        assertTrue(ReplayGainRules.albumInOrder(true, false, "a1", ids))
        assertFalse(ReplayGainRules.albumInOrder(true, true, "a1", ids)) // shuffled
        assertFalse(ReplayGainRules.albumInOrder(false, false, "a1", ids)) // started from a playlist
        assertFalse(ReplayGainRules.albumInOrder(true, false, "a1", listOf("a1", "a2"))) // mixed queue
        assertFalse(ReplayGainRules.albumInOrder(true, false, null, listOf(null))) // no album id
    }

    @Test fun oldSavedModesMigrateToOffOnceAndLaterChoicesSurvive() {
        assertEquals("Off", ReplayGainPrefs.migratedMode(0, "Album"))
        assertEquals("Off", ReplayGainPrefs.migratedMode(0, null))
        assertEquals("Track", ReplayGainPrefs.migratedMode(1, "Track"))
    }
}
