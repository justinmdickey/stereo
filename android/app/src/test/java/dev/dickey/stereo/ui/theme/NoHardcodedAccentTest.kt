package dev.dickey.stereo.ui.theme

import java.io.File
import org.junit.Assert.assertTrue
import org.junit.Test

/** Fails when the old gold (or a tone derived from it) is written down anywhere but the palette file: use the theme tokens. */
class NoHardcodedAccentTest {
    private val forbidden = listOf("E9B949", "3A2F14", "6E5822", "A98634")

    /** Files that may keep a literal, and why. */
    private val allowed = mapOf(
        "AccentColor.kt" to "the palette",
        "GenreMap.kt" to "one of the genre family colours, not the accent",
        "MixRecipes.kt" to "mix cover gradients, not the accent",
        "ic_launcher_background.xml" to "the launcher icon cannot change at runtime",
        "widget_preview_cover.xml" to "the widget picker preview image",
        "widget_preview_play.xml" to "the widget picker preview image",
    )

    @Test fun noGoldLiteralsOutsideThePaletteFile() {
        val root = generateSequence(File("").absoluteFile) { it.parentFile }.map { File(it, "src/main") }.first { it.isDirectory || false }
        val hits = root.walkTopDown().filter { it.isFile && (it.extension == "kt" || it.extension == "xml") && it.name !in allowed }
            .flatMap { f -> val t = f.readText().uppercase(); forbidden.filter { it in t }.map { "${f.name}: $it" } }.toList()
        assertTrue("Hardcoded accent colours (use Accent, AccentDim, DataMid, DataHigh): $hits", hits.isEmpty())
    }
}
