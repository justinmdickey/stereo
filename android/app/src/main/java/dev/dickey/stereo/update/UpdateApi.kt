package dev.dickey.stereo.update

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import kotlin.coroutines.coroutineContext

/** What [UpdateManager] needs from the release server. Faked in tests. */
interface UpdateSource {
    /** The highest version that carries an APK; null when there is none. */
    suspend fun latest(): ReleaseInfo?
    suspend fun download(info: ReleaseInfo, dir: File, progress: (done: Long, total: Long) -> Unit): File
}

/**
 * GitHub releases for one public repository; no sign-in. The release list comes from [baseUrl] (the GitHub API);
 * the APK and its `.sha256` must be on a GitHub host (github.com, which redirects to a githubusercontent.com
 * download host), so a release body cannot point the download anywhere else.
 */
class GitHubUpdateSource(
    client: OkHttpClient,
    private val baseUrl: String = DEFAULT_BASE,
    private val repo: String = DEFAULT_REPO,
    /** Always true in the app; tests and the debug fake server use plain http on one host. */
    private val requireHttps: Boolean = true,
) : UpdateSource {
    private val base: HttpUrl = baseUrl.toHttpUrl().also { require(!requireHttps || it.isHttps) { "updates need https" } }
    /** Redirects are followed, but never from https down to http. */
    internal val http: OkHttpClient = if (requireHttps) client.newBuilder().followSslRedirects(false).build() else client

    override suspend fun latest(): ReleaseInfo? = withContext(Dispatchers.IO) {
        // The list, not `releases/latest`: a newest release without an APK (a Linux-only one) must not hide the one before it.
        val url = base.newBuilder().addPathSegments("repos/$repo/releases").addQueryParameter("per_page", "30").build()
        ReleaseParser.newest(call(url) { it.body.string() })
    }

    override suspend fun download(info: ReleaseInfo, dir: File, progress: (Long, Long) -> Unit): File = withContext(Dispatchers.IO) {
        val shaUrl = info.sha256Url ?: throw UpdateException(UpdateException.Kind.NoChecksum, NO_CHECKSUM)
        val expected = Checksum.parse(call(trusted(shaUrl)) { it.body.string() }, info.apkName)
            ?: throw UpdateException(UpdateException.Kind.NoChecksum, NO_CHECKSUM)
        dir.mkdirs()
        dir.listFiles()?.forEach { it.delete() } // an older download is never reused
        val out = File(dir, info.apkName)
        val tmp = File(dir, info.apkName + ".part")
        val digest = MessageDigest.getInstance("SHA-256")
        var total = 0L
        try {
            call(trusted(info.apkUrl)) { resp ->
                val len = resp.body.contentLength().takeIf { it > 0 } ?: info.apkSize
                resp.body.byteStream().use { input ->
                    tmp.outputStream().use { output ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            coroutineContext.ensureActive()
                            val n = input.read(buf)
                            if (n < 0) break
                            output.write(buf, 0, n); digest.update(buf, 0, n); total += n
                            progress(total, len)
                        }
                    }
                }
            }
            if (info.apkSize > 0 && total != info.apkSize) {
                throw UpdateException(UpdateException.Kind.SizeMismatch, DAMAGED)
            }
            val actual = digest.digest().joinToString("") { "%02x".format(it) }
            if (actual != expected) throw UpdateException(UpdateException.Kind.ChecksumMismatch, DAMAGED)
            if (!tmp.renameTo(out)) throw IOException("could not move the download into place")
            out
        } catch (t: Throwable) {
            tmp.delete(); out.delete()
            throw t
        }
    }

    private fun trusted(url: String): HttpUrl {
        val u = url.toHttpUrl()
        val sameAsBase = u.host == base.host && u.port == base.port
        val github = u.host == "github.com" || u.host.endsWith(".githubusercontent.com")
        if (!(sameAsBase || github) || (requireHttps && !u.isHttps)) {
            throw UpdateException(UpdateException.Kind.UntrustedHost, "The release points at another server, so it was refused")
        }
        return u
    }

    private fun <T> call(url: HttpUrl, read: (okhttp3.Response) -> T): T {
        val req = Request.Builder().url(url).header("Accept", "application/vnd.github+json, */*").get().build()
        try {
            http.newCall(req).execute().use { resp ->
                when {
                    resp.code == 403 || resp.code == 429 -> throw UpdateException(UpdateException.Kind.Network, "Too many checks. Try again later")
                    !resp.isSuccessful -> throw UpdateException(UpdateException.Kind.Network, "The update server answered ${resp.code}")
                }
                return read(resp)
            }
        } catch (e: UpdateException) {
            throw e
        } catch (e: IOException) {
            throw UpdateException(UpdateException.Kind.Network, UpdateException.UNREACHABLE)
        }
    }

    companion object {
        const val DEFAULT_BASE = "https://api.github.com"
        const val DEFAULT_REPO = "justinmdickey/stereo"
        private const val NO_CHECKSUM = "The release has no checksum, so it was not installed"
        private const val DAMAGED = "The download was damaged, so it was deleted"
    }
}
