package dev.dickey.stereo.ui.settings

import dev.dickey.stereo.api.SubsonicException
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.SerializationException
import java.io.IOException
import java.net.UnknownServiceException
import javax.net.ssl.SSLException

/**
 * Connect: run [check] with what is typed and call [save] only when it passed. A failed check saves nothing and returns the
 * one-sentence error ([ServerErrors.describe] already applied by the caller's check, or [describe] here).
 */
suspend fun connectThenSave(check: suspend () -> Result<Unit>, save: suspend () -> Unit, describe: (Throwable) -> String): String? {
    val result = try { check() } catch (e: CancellationException) { throw e } catch (e: Exception) { Result.failure(e) }
    val failure = result.exceptionOrNull() ?: run { save(); return null }
    return describe(failure)
}

/** The shared error lines of the Server screen: one sentence, says what to do, no codes. */
object ServerErrors {
    /** [product] fills "That address isn't a {product} server."; [refused] is "username or password" / "token" / "key". */
    fun describe(e: Throwable, product: String, refused: Refused = Refused.Login): String = when {
        e is NotThisProduct -> "That address isn't a $product server."
        e is HttpRefused -> refused.line
        e is SubsonicException && (e.code == 40 || e.code == 41 || e.message?.contains("HTTP 401") == true || e.message?.contains("HTTP 403") == true) -> refused.line
        e is SubsonicException -> "That address isn't a $product server."
        e is SerializationException -> "That address isn't a $product server."
        e is IllegalArgumentException -> e.message ?: "Check the address."
        e is UnknownServiceException -> "Use https, or a local address."
        e is SSLException -> "Secure connection failed."
        e is IOException -> "Can't reach the server. Check the address."
        else -> "Something went wrong. Try again."
    }

    enum class Refused(val line: String) {
        Login("Wrong username or password."),
        Token("That token was refused."),
        Key("That key was refused."),
    }

    class NotThisProduct : Exception()
    class HttpRefused : Exception()
}
