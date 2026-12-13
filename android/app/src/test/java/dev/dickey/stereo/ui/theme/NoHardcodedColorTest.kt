package dev.dickey.stereo.ui.theme

import java.io.File
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Both themes mean no screen may paint a literal black or white (it vanishes on one of the two grounds). Colour comes from the
 * tokens in ui/theme (Background, TextPrimary, Raised, Scrim, ScrimBase, OnAccent, ...). The theme package itself is exempt; the
 * other exceptions are listed below with the reason.
 */
class NoHardcodedColorTest {
    private val forbidden = listOf(
        Regex("""\bColor\.(Black|White|Gray|DarkGray|LightGray|Red|Green|Blue|Yellow|Cyan|Magenta)\b"""),
        Regex("""android\.graphics\.Color\.(BLACK|WHITE)"""),
        Regex("""0x[Ff]{2}0{6}\b"""),
        Regex("""0x[Ff]{8}\b"""),
        Regex("""\bColor\(0x"""),
        Regex("""\bColor\.parseColor"""),
        Regex("""#(000000|FFFFFF|000|FFF)\b""", RegexOption.IGNORE_CASE),
    )

    /** Files that may keep a literal, and why. */
    private val allowed = mapOf(
        "WrappedShare.kt" to "the share picture leaves the app and is dark in every theme on purpose",
        "GenreMap.kt" to "genre family colours, data hues rather than chrome",
        "MixRecipes.kt" to "mix cover gradients, the same in both themes",
    )

    private fun sources(): List<File> {
        val root = generateSequence(File("").absoluteFile) { it.parentFile }.map { File(it, "src/main") }.first { it.isDirectory }
        return root.walkTopDown().filter { it.isFile && it.extension in setOf("kt") && !it.path.contains("/ui/theme/") && it.name !in allowed }.toList()
    }

    @Test fun noBlackOrWhiteLiteralsOutsideTheThemeFiles() {
        val hits = sources().flatMap { f ->
            f.readLines().mapIndexedNotNull { i, line ->
                val code = line.substringBefore("//")
                if (forbidden.any { it.containsMatchIn(code) }) "${f.name}:${i + 1}: ${line.trim()}" else null
            }
        }
        assertTrue("Colour literals outside ui/theme (use the tokens): $hits", hits.isEmpty())
    }

    @Test fun theGuardCanFail() {
        assertTrue(forbidden.any { it.containsMatchIn("tint = Color.Black") })
        assertTrue(forbidden.any { it.containsMatchIn("background(Color(0xFF141414))") })
        assertTrue(forbidden.any { it.containsMatchIn("val x = 0xFF000000") })
        assertTrue(forbidden.none { it.containsMatchIn("tint = Color.Transparent") })
        assertTrue(forbidden.none { it.containsMatchIn("Color(argb)") })
    }
}
