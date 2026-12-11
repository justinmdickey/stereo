package dev.dickey.stereo.playback

import dev.dickey.stereo.api.ServerPlayQueue
import dev.dickey.stereo.api.Song
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

class ResumeRuleTest {
    private fun q(by: String?, current: String = "s2", pos: Long = 134_000) =
        ServerPlayQueue(listOf(Song("s1"), Song("s2")), current, pos, Instant.parse("2026-12-07T10:00:00Z"), by)

    @Test fun `another client's queue is offered`() =
        assertTrue(ResumeRule.shouldOffer(q("Stereo Desktop"), "Stereo Android", false, null, 0))

    @Test fun `our own save is never offered`() =
        assertFalse(ResumeRule.shouldOffer(q("Stereo Android"), "Stereo Android", false, null, 0))

    @Test fun `an answered queue is not offered again`() =
        assertFalse(ResumeRule.shouldOffer(q("Stereo Desktop"), "Stereo Android", true, null, 0))

    @Test fun `already at that spot is not offered`() {
        assertFalse(ResumeRule.shouldOffer(q("Stereo Desktop"), "Stereo Android", false, "s2", 133_000))
        assertTrue(ResumeRule.shouldOffer(q("Stereo Desktop"), "Stereo Android", false, "s2", 10_000))
    }

    @Test fun `empty queue is not offered`() =
        assertFalse(ResumeRule.shouldOffer(q("x").copy(entries = emptyList()), "Stereo Android", false, null, 0))
}

class SyncSignatureTest {
    @org.junit.Test
    fun `reorders and removals change it, small position moves do not`() {
        val a = listOf("s1", "s2", "s3")
        val b = listOf("s1", "s3", "s2")
        org.junit.Assert.assertNotEquals(syncSignature(a, "s1", 0), syncSignature(b, "s1", 0))
        org.junit.Assert.assertEquals(syncSignature(a, "s1", 1_000), syncSignature(a, "s1", 4_999))
        org.junit.Assert.assertNotEquals(syncSignature(a, "s1", 1_000), syncSignature(a, "s1", 5_000))
        org.junit.Assert.assertNotEquals(syncSignature(a, "s1", 0), syncSignature(a, "s2", 0))
    }
}
