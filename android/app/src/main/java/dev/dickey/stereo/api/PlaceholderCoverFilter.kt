package dev.dickey.stereo.api

import okhttp3.Interceptor
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import java.security.MessageDigest

/**
 * Navidrome answers getCoverArt for an album with no artwork with its own placeholder image
 * (`resources/album-placeholder.webp`, and `artist-placeholder.webp` for artists) instead of an
 * error. It never resizes those, so their bytes are constant. This interceptor turns them into a
 * 404 so the UI draws Stereo's own placeholder instead.
 *
 * Hashes are from Navidrome v0.64.2. A server admin can override them (`<DataFolder>/resources/`),
 * in which case covers simply show the server's image, as before.
 */
class PlaceholderCoverFilter(
    private val placeholders: Map<Int, String> = NAVIDROME_PLACEHOLDERS,
) : Interceptor {
    private val maxSize = placeholders.keys.maxOrNull() ?: 0

    override fun intercept(chain: Interceptor.Chain): Response {
        val response = chain.proceed(chain.request())
        if (!response.isSuccessful || chain.request().url.encodedPath.endsWith("/getCoverArt").not()) return response
        val declared = response.body.contentLength()
        if (declared >= 0 && (declared > maxSize || declared.toInt() !in placeholders)) return response
        // Reads at most maxSize + 1 bytes; anything bigger can't be a placeholder.
        val head = response.peekBody(maxSize + 1L).bytes()
        if (head.size > maxSize || placeholders[head.size] != sha256(head)) return response
        response.close()
        return Response.Builder()
            .request(chain.request())
            .protocol(Protocol.HTTP_1_1)
            .code(404)
            .message("Navidrome placeholder")
            .body(ByteArray(0).toResponseBody(null))
            .build()
    }

    companion object {
        val NAVIDROME_PLACEHOLDERS = mapOf(
            69_228 to "273a4dbd61dfbb0a12d5d8ffe780eb7a3d4d000bc9771c5411cc70ae4dfa8a1f", // album
            546 to "521259c652af6d43cb124876106258d93b6b6f7fbe7ad2c73e8345875afe4dcf", // artist
        )

        fun sha256(bytes: ByteArray): String =
            MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
    }
}
