package dev.dickey.stereo.data

import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.api.SubsonicException
import kotlinx.coroutines.CancellationException
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import java.io.IOException

/** Sign-in: validates the server with `ping`, and only then stores the credentials. */
class AuthRepository(
    private val store: SessionStore,
    private val http: OkHttpClient,
    private val clientFor: (Credentials) -> SubsonicClient = { SubsonicClient(it.serverUrl, it.username, it.password, http) },
) {
    suspend fun signIn(rawUrl: String, username: String, password: String): Result<Credentials> {
        val url = normalizeUrl(rawUrl) ?: return Result.failure(IllegalArgumentException("That is not a valid server address"))
        if (username.isBlank() || password.isEmpty()) return Result.failure(IllegalArgumentException("Enter your username and password"))
        val creds = Credentials(url, username.trim(), password)
        return try {
            if (!clientFor(creds).ping()) throw SubsonicException(-1, "ping failed")
            store.save(creds)
            Result.success(creds)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    suspend fun signOut() = store.clear()

    companion object {
        /** "host" becomes "https://host"; a trailing slash is dropped; anything that is not http(s) is rejected. */
        fun normalizeUrl(raw: String): String? {
            val t = raw.trim()
            if (t.isEmpty()) return null
            val withScheme = if (t.contains("://")) t else "https://$t"
            val url = withScheme.toHttpUrlOrNull() ?: return null
            return url.toString().trimEnd('/')
        }

        /** What to tell the user; never exposes stack traces. */
        fun describe(e: Throwable): String = when (e) {
            is SubsonicException -> when (e.code) {
                40, 41 -> "Wrong username or password"
                -1 -> e.message?.removePrefix("Subsonic error -1: ") ?: "The server answered with an error"
                else -> "The server refused the request (code ${e.code})"
            }
            is IllegalArgumentException -> e.message ?: "Invalid input"
            is IOException -> "Can't reach the server. Check the address and your connection."
            else -> "Something went wrong (${e.javaClass.simpleName})"
        }
    }
}
