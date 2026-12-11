package dev.dickey.stereo.playback

import androidx.media3.common.MediaItem
import androidx.media3.common.Metadata
import androidx.media3.common.Player
import androidx.media3.common.Timeline
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.extractor.metadata.id3.InternalFrame
import androidx.media3.extractor.metadata.id3.TextInformationFrame
import androidx.media3.extractor.metadata.vorbis.VorbisComment

const val EXTRA_REPLAY_GAIN = "replayGain"
const val GAIN_LOG_TAG = "STEREO_LOG_GAIN"

fun gainLogLine(via: String, songId: String, a: Applied) = "via=$via song=$songId origin=${a.origin} gain=${"%+.2f".format(a.db)} dB volume=${"%.4f".format(a.linear())}"

/**
 * Keeps the [GainProcessor] at the right gain: for the playing song at every item change (and when the settings, shuffle,
 * the queue or the stream's own tags change), and a per-queue-item table the renderer uses to switch on the first sample
 * of the next song. Main thread (player listener).
 */
@UnstableApi
class ReplayGainController(
    private val player: Player,
    private val processor: GainProcessor,
    private val settings: () -> ReplayGainSettings,
    /** True when the queue was started from an album page or tile. */
    private val fromAlbum: () -> Boolean,
    private val log: (String) -> Unit = {},
) : Player.Listener {
    private val tags = HashMap<String, TagGain>()
    private var lastLogged: String? = null

    private fun isSong(item: MediaItem?) = item != null && !item.mediaId.startsWith("dj:")

    private fun albumIdOf(item: MediaItem) = item.mediaMetadata.extras?.getString("albumId")

    private fun gainOf(item: MediaItem, st: ReplayGainSettings, inOrder: Boolean): Applied {
        if (!isSong(item)) return Applied.UNITY // radio DJ breaks are never adjusted
        val server = ReplayGain.fromJson(item.mediaMetadata.extras?.getString(EXTRA_REPLAY_GAIN))
        return ReplayGainRules.compute(st, inOrder, server, tags[item.mediaId])
    }

    /** Recompute everything. [why] is for the log; a change in the current song's gain is logged, and so is every item change. */
    fun apply(why: String) {
        val st = settings()
        val tl = player.currentTimeline
        val shuffle = player.shuffleModeEnabled
        val from = fromAlbum()
        val items = ArrayList<MediaItem>(tl.windowCount)
        val w = Timeline.Window()
        for (i in 0 until tl.windowCount) items += tl.getWindow(i, w).mediaItem
        val albums = items.filter { isSong(it) }.map { albumIdOf(it) }
        processor.table.clear()
        val ww = Timeline.Window()
        val p = Timeline.Period()
        for (i in 0 until tl.windowCount) {
            val item = items[i]
            val inOrder = ReplayGainRules.albumInOrder(from, shuffle, albumIdOf(item), albums)
            tl.getWindow(i, ww)
            val uid = tl.getPeriod(ww.firstPeriodIndex, p, true).uid ?: continue
            processor.table[uid] = GainSlot(item.mediaId, gainOf(item, st, inOrder))
        }
        val cur = player.currentMediaItem
        val a = if (cur == null) Applied.UNITY else gainOf(cur, st, ReplayGainRules.albumInOrder(from, shuffle, albumIdOf(cur), albums))
        processor.gain = a.linear()
        val line = gainLogLine(why, cur?.mediaId.orEmpty(), a) + " mode=${st.mode} preamp=${st.preampDb}"
        val key = "${cur?.mediaId}|${a.db}|${a.origin}"
        if (why == "transition" || key != lastLogged) log(line)
        lastLogged = key
    }

    override fun onMediaItemTransition(mediaItem: MediaItem?, reason: Int) = apply("transition")
    override fun onShuffleModeEnabledChanged(shuffleModeEnabled: Boolean) = apply("shuffle")
    override fun onTimelineChanged(timeline: Timeline, reason: Int) = apply("queue")

    override fun onTracksChanged(tracks: Tracks) {
        val pairs = ArrayList<Pair<String, String>>()
        for (g in tracks.groups) for (i in 0 until g.length) if (g.isTrackSelected(i)) g.getTrackFormat(i).metadata?.let { pairs += entriesOf(it) }
        take(pairs)
    }

    override fun onMetadata(metadata: Metadata) = take(entriesOf(metadata))

    private fun take(pairs: List<Pair<String, String>>) {
        val id = player.currentMediaItem?.mediaId ?: return
        val found = TagGain.fromPairs(pairs)
        if (found == TagGain()) return
        tags[id] = (tags[id] ?: TagGain()).merge(found)
        if (tags.size > 64) tags.keys.firstOrNull { it != id }?.let { tags.remove(it) }
        apply("tags")
    }

    companion object {
        /** (key, value) text entries of ID3 TXXX frames, iTunes atoms and Vorbis comments. */
        fun entriesOf(m: Metadata): List<Pair<String, String>> {
            val out = ArrayList<Pair<String, String>>()
            for (i in 0 until m.length()) {
                when (val e = m[i]) {
                    is TextInformationFrame -> if (e.id == "TXXX" && e.description != null && e.values.isNotEmpty()) out += e.description!! to e.values[0]
                    is InternalFrame -> { val d = e.description; val t = e.text; if (d != null && t != null) out += d to t }
                    is VorbisComment -> out += e.key to e.value
                }
            }
            return out
        }
    }
}
