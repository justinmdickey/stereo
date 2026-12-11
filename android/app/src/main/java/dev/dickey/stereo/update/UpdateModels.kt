package dev.dickey.stereo.update

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.longOrNull

/** One GitHub release that carries an installable APK and its checksum file. */
data class ReleaseInfo(
    val tag: String,
    val version: String,
    val apkName: String,
    val apkUrl: String,
    val apkSize: Long,
    /** URL of the `.sha256` asset; null when the release has none (the app then refuses to install). */
    val sha256Url: String?,
    val notes: String,
)

/**
 * Parses GitHub's `GET /repos/{owner}/{repo}/releases/latest` by hand (no reflection, so R8 cannot break it).
 * Returns null when the release is a draft or prerelease or has no `stereo-*.apk` asset.
 */
object ReleaseParser {
    fun parse(json: String): ReleaseInfo? {
        val root = runCatching { Json.parseToJsonElement(json).jsonObject }.getOrNull() ?: return null
        if (root.bool("draft") || root.bool("prerelease")) return null
        val tag = root.str("tag_name") ?: return null
        val assets = (root["assets"] as? JsonArray)?.mapNotNull { it as? JsonObject }.orEmpty()
        val apk = assets.firstOrNull { val n = it.str("name").orEmpty(); n.startsWith("stereo-") && n.endsWith(".apk") } ?: return null
        val apkName = apk.str("name") ?: return null
        val url = apk.str("browser_download_url") ?: return null
        val sha = assets.firstOrNull { it.str("name") == "$apkName.sha256" }?.str("browser_download_url")
        return ReleaseInfo(
            tag = tag, version = tag.removePrefix("v"), apkName = apkName, apkUrl = url,
            apkSize = (apk["size"] as? JsonPrimitive)?.longOrNull ?: -1, sha256Url = sha, notes = root.str("body").orEmpty(),
        )
    }

    private fun JsonObject.str(k: String) = (this[k] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull
    private fun JsonObject.bool(k: String) = (this[k] as? JsonPrimitive)?.contentOrNull == "true"
}

/** `major.minor.patch` comparison; anything after `-` or `+` is ignored, a missing part is 0. */
object Versions {
    fun parse(v: String): List<Int>? {
        val core = v.trim().removePrefix("v").substringBefore('-').substringBefore('+')
        val parts = core.split('.')
        if (parts.isEmpty() || parts.size > 4) return null
        return parts.map { it.toIntOrNull() ?: return null }
    }

    fun isNewer(candidate: String, current: String): Boolean {
        val a = parse(candidate) ?: return false
        val b = parse(current) ?: return false
        for (i in 0 until maxOf(a.size, b.size)) {
            val x = a.getOrElse(i) { 0 }; val y = b.getOrElse(i) { 0 }
            if (x != y) return x > y
        }
        return false
    }
}

/** The `.sha256` asset: `<64 hex>  <file name>` (sha256sum output) or the bare hex. */
object Checksum {
    private val HEX = Regex("^[0-9a-fA-F]{64}$")

    fun parse(text: String, fileName: String): String? {
        for (line in text.lineSequence()) {
            val t = line.trim()
            if (t.isEmpty()) continue
            val hash = t.substringBefore(' ').substringBefore('\t')
            if (!HEX.matches(hash)) continue
            val name = t.removePrefix(hash).trim().removePrefix("*")
            if (name.isEmpty() || name == fileName) return hash.lowercase()
        }
        return null
    }
}

/** Why an update step failed, in words the Settings screen can show. */
class UpdateException(val kind: Kind, message: String) : Exception(message) {
    enum class Kind { Network, BadRelease, NoChecksum, ChecksumMismatch, SizeMismatch, UntrustedHost, Install }
}

/** What the updater is doing; the banner and Settings render this. */
sealed interface UpdateState {
    /** Debug builds have another application id: a release APK would install beside them, not over them. */
    data object Disabled : UpdateState
    data object Idle : UpdateState
    data object Checking : UpdateState
    data class UpToDate(val checkedAtMillis: Long) : UpdateState
    data class Available(val info: ReleaseInfo) : UpdateState
    data class Downloading(val info: ReleaseInfo, val done: Long, val total: Long) : UpdateState
    data class NeedsInstallPermission(val info: ReleaseInfo) : UpdateState
    data class Installing(val info: ReleaseInfo) : UpdateState
    /** Android is waiting for the user's confirmation tap; the confirm screen is held until the app is in front (or a notification is tapped). */
    data class AwaitingConfirmation(val info: ReleaseInfo) : UpdateState
    data class Failed(val message: String, val info: ReleaseInfo? = null) : UpdateState
}
