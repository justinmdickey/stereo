package dev.dickey.stereo.playback

import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor.AudioFormat
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Proves the gain really scales the audio: samples go in, scaled samples come out. */
class GainProcessorTest {
    private fun pcm16(vararg v: Int): ByteBuffer = ByteBuffer.allocate(v.size * 2).order(ByteOrder.nativeOrder()).also { b -> v.forEach { b.putShort(it.toShort()) }; b.flip() }

    private fun run16(p: GainProcessor, input: IntArray): IntArray {
        p.queueInput(pcm16(*input))
        val out = p.output
        return IntArray(out.remaining() / 2) { out.getShort().toInt() }
    }

    private fun ready(gain: Double, channels: Int = 2, encoding: Int = C.ENCODING_PCM_16BIT): GainProcessor {
        val p = GainProcessor()
        p.configure(AudioFormat(44100, channels, encoding))
        p.flush()
        p.gain = gain
        p.flush() // starts at the new gain, no fade
        return p
    }

    @Test fun cutsBySixDb() {
        val g = Math.pow(10.0, -6.0 / 20)
        val out = run16(ready(g), intArrayOf(10000, -10000, 20000, -20000))
        assertEquals(listOf(5012, -5012, 10024, -10024), out.toList())
    }

    @Test fun boostsAbovePlayerVolumeLimit() {
        val out = run16(ready(2.0), intArrayOf(1000, -1000, 3000, -3000))
        assertEquals(listOf(2000, -2000, 6000, -6000), out.toList())
    }

    @Test fun boostSaturatesAtFullScaleInsteadOfWrapping() {
        val out = run16(ready(2.0), intArrayOf(30000, -30000, 100, -100))
        assertEquals(listOf(32767, -32768, 200, -200), out.toList())
    }

    @Test fun unityLeavesSamplesAlone() {
        val input = intArrayOf(1, -2, 300, -400, 32767, -32768)
        assertEquals(input.toList(), run16(ready(1.0), input).toList())
    }

    @Test fun scalesFloatPcm() {
        val p = ready(0.5, encoding = C.ENCODING_PCM_FLOAT)
        val b = ByteBuffer.allocate(16).order(ByteOrder.nativeOrder()).putFloat(0.8f).putFloat(-0.8f).putFloat(0.2f).putFloat(0f).flip() as ByteBuffer
        p.queueInput(b)
        val o = p.output
        assertEquals(listOf(0.4f, -0.4f, 0.1f, 0f), List(4) { o.getFloat() })
    }

    @Test fun aGainChangeFadesInsteadOfJumping() {
        val p = ready(1.0)
        p.gain = 0.5
        val out = run16(p, IntArray(4096) { 10000 })
        assertTrue(out[0] > 9900) // starts at the old level
        assertTrue(out[100] in 5000..9999) // in the middle of the fade
        assertEquals(5000, out[4000]) // settled
    }

    @Test fun otherEncodingsAreLeftUntouched() {
        val p = GainProcessor()
        p.configure(AudioFormat(44100, 2, C.ENCODING_PCM_24BIT))
        assertFalse(p.isActive)
        p.configure(AudioFormat(44100, 2, C.ENCODING_PCM_16BIT))
        assertTrue(p.isActive)
    }
}
