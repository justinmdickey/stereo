package dev.dickey.stereo.playback

import android.content.Context
import android.os.Handler
import androidx.media3.common.Format
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.Renderer
import androidx.media3.exoplayer.audio.AudioRendererEventListener
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import androidx.media3.exoplayer.audio.MediaCodecAudioRenderer
import androidx.media3.exoplayer.mediacodec.MediaCodecAdapter
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector
import androidx.media3.exoplayer.source.MediaSource

/**
 * Renderers whose audio chain ends in the ReplayGain [GainProcessor]. The audio buffer holds a few hundred ms of the next
 * song by the time ExoPlayer reports the item change, so the gain switches here instead, at the moment the decoder starts
 * handing over the next song's samples (gapless playback keeps going without a flush). [ReplayGainController] still sets the
 * gain at the item change as well; this hook only makes the switch land on the first sample.
 */
@UnstableApi
class GainRenderersFactory(context: Context, private val processor: GainProcessor, private val log: (String) -> Unit) : DefaultRenderersFactory(context) {
    override fun buildAudioSink(context: Context, enableFloatOutput: Boolean, enableAudioTrackPlaybackParams: Boolean): AudioSink =
        DefaultAudioSink.Builder(context)
            .setEnableFloatOutput(enableFloatOutput)
            .setEnableAudioTrackPlaybackParams(enableAudioTrackPlaybackParams)
            .setAudioProcessors(arrayOf(processor))
            .build()

    override fun buildAudioRenderers(
        context: Context, extensionRendererMode: Int, mediaCodecSelector: MediaCodecSelector, enableDecoderFallback: Boolean,
        audioSink: AudioSink, eventHandler: Handler, eventListener: AudioRendererEventListener, out: ArrayList<Renderer>,
    ) {
        out.add(GainAudioRenderer(context, codecAdapterFactory, mediaCodecSelector, enableDecoderFallback, eventHandler, eventListener, audioSink, processor, log))
    }
}

@UnstableApi
class GainAudioRenderer(
    context: Context, factory: MediaCodecAdapter.Factory, selector: MediaCodecSelector, fallback: Boolean,
    handler: Handler, listener: AudioRendererEventListener, sink: AudioSink,
    private val processor: GainProcessor, private val log: (String) -> Unit,
) : MediaCodecAudioRenderer(context, factory, selector, fallback, handler, listener, sink) {
    /**
     * The stream being output now, then the ones handed over since (playback thread only). The first stream gets no
     * "processed" callback, so the head is always the current one and each callback moves on to the next.
     */
    private val pending = ArrayDeque<Any>()

    override fun onStreamChanged(formats: Array<Format>, startPositionUs: Long, offsetUs: Long, mediaPeriodId: MediaSource.MediaPeriodId) {
        super.onStreamChanged(formats, startPositionUs, offsetUs, mediaPeriodId)
        if (pending.lastOrNull() != mediaPeriodId.periodUid) pending.addLast(mediaPeriodId.periodUid)
    }

    override fun onPositionReset(positionUs: Long, joining: Boolean, sampleStreamIsResetToKeyFrame: Boolean) {
        super.onPositionReset(positionUs, joining, sampleStreamIsResetToKeyFrame)
        while (pending.size > 1) pending.removeFirst() // a seek drops the streams queued behind the newest, which is now current
    }

    override fun onProcessedStreamChange() {
        super.onProcessedStreamChange()
        if (pending.size > 1) pending.removeFirst()
        val uid = pending.firstOrNull() ?: return
        val slot = processor.table[uid] ?: return
        processor.gain = slot.applied.linear()
        log(gainLogLine("stream-start", slot.songId, slot.applied))
    }
}
