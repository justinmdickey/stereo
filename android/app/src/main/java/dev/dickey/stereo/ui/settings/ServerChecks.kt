package dev.dickey.stereo.ui.settings

import dev.dickey.stereo.data.AuthRepository
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.TimeUnit

/** The cheap requests behind "Connect" and the status dot: one GET each, 5 s, nothing sent that the server does not need. */
object ServerChecks {
    private const val TIMEOUT_S = 5L

    private fun OkHttpClient.quick() = newBuilder().callTimeout(TIMEOUT_S, TimeUnit.SECONDS).build()

    /** The radio server answers `/healthz` with `{"ok": true}` and needs no sign-in. */
    suspend fun radio(http: OkHttpClient, rawUrl: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val base = AuthRepository.normalizeUrl(rawUrl) ?: throw IllegalArgumentException("Check the address.")
            val url = base.toHttpUrlOrNull()?.newBuilder()?.addPathSegment("healthz")?.build() ?: throw IllegalArgumentException("Check the address.")
            http.quick().newCall(Request.Builder().url(url).build()).execute().use { r ->
                if (!r.isSuccessful) throw ServerErrors.NotThisProduct()
                val ok = runCatching { Json.parseToJsonElement(r.body.string()).jsonObject["ok"]?.jsonPrimitive?.content == "true" }.getOrDefault(false)
                if (!ok) throw ServerErrors.NotThisProduct()
            }
        }
    }

    /** A custom AI endpoint is OpenAI-compatible: `GET {address}/models`, with the key as a bearer token when there is one. */
    suspend fun aiModels(http: OkHttpClient, rawUrl: String, apiKey: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val base = AuthRepository.normalizeUrl(rawUrl) ?: throw IllegalArgumentException("Check the address.")
            val url = base.toHttpUrlOrNull()?.newBuilder()?.addPathSegment("models")?.build() ?: throw IllegalArgumentException("Check the address.")
            val req = Request.Builder().url(url).apply { if (apiKey.isNotEmpty()) header("Authorization", "Bearer $apiKey") }.build()
            http.quick().newCall(req).execute().use { r ->
                when {
                    r.code == 401 || r.code == 403 -> throw ServerErrors.HttpRefused()
                    !r.isSuccessful -> throw ServerErrors.NotThisProduct()
                }
            }
        }
    }
}
