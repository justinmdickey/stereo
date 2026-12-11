package dev.dickey.stereo.playback

import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor.AudioFormat
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap

/**
 * Scales PCM by a linear gain (ReplayGain). player.volume cannot go above 1.0, so boosts need a stage in the audio chain.
 * 16-bit samples are saturated at full scale (a boost can never wrap around); float is left as it is. The gain can be set
 * from any thread; a change fades over about 20 ms so a settings change does not click.
 */
/** What a queued song will play at. */
data class GainSlot(val songId: String, val applied: Applied)

@UnstableApi
class GainProcessor : BaseAudioProcessor() {
    @Volatile var gain: Double = 1.0
    private var applied = 1.0
    private var channels = 2

    /** The gain per period of the queue (the period uid ExoPlayer uses for a stream), filled by [ReplayGainController]. */
    val table = ConcurrentHashMap<Any, GainSlot>()

    override fun onConfigure(inputAudioFormat: AudioFormat): AudioFormat {
        // Anything else (24-bit, passthrough) is not touched: the processor stays inactive for it.
        if (inputAudioFormat.encoding != C.ENCODING_PCM_16BIT && inputAudioFormat.encoding != C.ENCODING_PCM_FLOAT) return AudioFormat.NOT_SET
        channels = inputAudioFormat.channelCount.coerceAtLeast(1)
        return inputAudioFormat
    }

    override fun onFlush() { applied = gain } // a seek or a new stream: no fade across the gap

    override fun queueInput(inputBuffer: ByteBuffer) {
        val size = inputBuffer.remaining()
        if (size == 0) return
        val out = replaceOutputBuffer(size)
        val target = gain
        val start = applied
        val float = inputAudioFormat.encoding == C.ENCODING_PCM_FLOAT
        val bytes = if (float) 4 else 2
        val frames = size / (bytes * channels)
        val fadeFrames = if (start == target) 0 else minOf(frames, FADE_FRAMES)
        var frame = 0
        while (inputBuffer.remaining() >= bytes * channels) {
            val g = if (frame < fadeFrames) start + (target - start) * (frame + 1) / fadeFrames else target
            for (c in 0 until channels) {
                if (float) out.putFloat((inputBuffer.getFloat() * g).toFloat())
                else out.putShort(Math.round(inputBuffer.getShort() * g).toInt().coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort())
            }
            frame++
        }
        while (inputBuffer.hasRemaining()) out.put(inputBuffer.get()) // a partial frame, should not happen
        applied = target
        out.flip()
    }

    private companion object { const val FADE_FRAMES = 1024 }
}
