package dev.dickey.stereo.playback

import android.content.Context
import android.net.Uri
import androidx.media3.common.C
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.TransferListener
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.ContentMetadata
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import java.io.File

/**
 * The bounded on-disk buffer behind "Buffer ahead": a Media3 [SimpleCache] in the app's cache directory (the system may
 * clear it, nothing depends on it) with a least-recently-used evictor capped at [QueueBuffer.MAX_BYTES]. Explicit
 * downloads are separate files in their own folder and never enter or leave this cache.
 */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class QueueBufferCache(context: Context, maxBytes: Long = QueueBuffer.MAX_BYTES, dir: File = File(context.cacheDir, "queue-buffer")) {
    val cache = SimpleCache(dir, LeastRecentlyUsedCacheEvictor(maxBytes), StandaloneDatabaseProvider(context))

    /** True when every byte of [key] is stored (its length is known and all of it is cached). */
    fun isComplete(key: String): Boolean {
        val len = ContentMetadata.getContentLength(cache.getContentMetadata(key))
        return len != C.LENGTH_UNSET.toLong() && len >= 0 && cache.isCached(key, 0, len)
    }

    /** Throws a half-stored stream away (a transcoded one cannot be continued). */
    fun discard(key: String) { runCatching { cache.removeResource(key) } }

    /** Wraps [upstream] so keyed streams are read through the cache (and stored as they are read). */
    fun factory(upstream: DataSource.Factory): DataSource.Factory = DataSource.Factory {
        GatedDataSource(this, CacheDataSource.Factory().setCache(cache).setUpstreamDataSourceFactory(upstream).setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR).createDataSource(), upstream.createDataSource())
    }

    /** The data source the prefetcher writes through: always the cache, [upstream] for what is missing. */
    fun writer(upstream: DataSource.Factory): CacheDataSource =
        CacheDataSource.Factory().setCache(cache).setUpstreamDataSourceFactory(upstream).setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR).createDataSource()
}

/**
 * Chooses per open: through the cache for a stream with a cache key ([QueueBuffer.useCache]), straight to the network for
 * everything else (downloads, DJ clips, a half-seen transcode).
 */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class GatedDataSource(
    private val owner: QueueBufferCache,
    private val cached: DataSource,
    private val direct: DataSource,
) : DataSource {
    private var active: DataSource? = null

    override fun addTransferListener(transferListener: TransferListener) {
        cached.addTransferListener(transferListener)
        direct.addTransferListener(transferListener)
    }

    override fun open(dataSpec: DataSpec): Long {
        val use = if (QueueBuffer.useCache(dataSpec.key) { owner.isComplete(it) }) cached else direct
        active = use
        return use.open(dataSpec)
    }

    override fun read(buffer: ByteArray, offset: Int, length: Int): Int = active!!.read(buffer, offset, length)
    override fun getUri(): Uri? = active?.uri
    override fun getResponseHeaders(): Map<String, List<String>> = active?.responseHeaders ?: emptyMap()
    override fun close() { try { active?.close() } finally { active = null } }
}
