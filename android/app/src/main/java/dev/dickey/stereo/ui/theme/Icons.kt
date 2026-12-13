package dev.dickey.stereo.ui.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp

/** The placeholder ink of a vector icon: always tinted at the call site, so it never shows as black. */
val IconInk = Color(0xFF000000)

/** The mockups' own 24×24 line icons, built from their SVG path data so the app matches them exactly. */
object StereoIcons {
    private fun build(path: String, filled: Boolean, strokeWidth: Float): ImageVector =
        ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
            .addPath(
                pathData = addPathNodes(path),
                fill = if (filled) SolidColor(IconInk) else null,
                stroke = if (filled) null else SolidColor(IconInk),
                strokeLineWidth = strokeWidth,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
            .build()

    private fun line(path: String, strokeWidth: Float = 2f) = build(path, filled = false, strokeWidth = strokeWidth)
    private fun solid(path: String) = build(path, filled = true, strokeWidth = 0f)

    val Home = line("M3 11l9-7 9 7v9a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z")
    val Artists = line("M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM4 21a8 8 0 0 1 16 0")
    val Search = line("M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM21 21l-5-5")
    /** Three books on a shelf: the Library tab. */
    val Library = line("M5 4v16M10 4v16M15 4l4 16")
    val Playlists = line("M4 6h12M4 12h12M4 18h8M17 15v6M14 18h6")
    /** Broadcast waves around a dot: the Radio tab. */
    val Radio = line("M4.9 19.1a10 10 0 0 1 0-14.2M19.1 4.9a10 10 0 0 1 0 14.2M7.8 16.2a6 6 0 0 1 0-8.4M16.2 7.8a6 6 0 0 1 0 8.4M12 13a1 1 0 1 0 0-2 1 1 0 0 0 0 2z")

    val ChevronDown = line("M6 9l6 6 6-6")
    val ChevronRight = line("M9 5l7 7-7 7")
    val Back = line("M15 5l-7 7 7 7")
    val Close = line("M6 6l12 12M18 6L6 18")
    val Plus = line("M12 5v14M5 12h14")
    val Settings = line(
        "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z" +
            "M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21" +
            "a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1" +
            "a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1" +
            "a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5" +
            " 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21" +
            "a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z",
    )

    /** Small "saved offline" arrow. */
    val Downloaded = line("M12 4v12M6 11l6 6 6-6M5 20h14", strokeWidth = 2.2f)

    /** The download toggle: an arrow in a circle. */
    val DownloadCircle = line("M2 12a10 10 0 1 0 20 0 10 10 0 1 0-20 0zM12 7v8M8.5 11.5L12 15l3.5-3.5")

    val Heart = line("M12 20s-7-4.5-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.5-7 10-7 10z")
    val HeartFilled = solid("M12 20s-7-4.5-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.5-7 10-7 10z")
    val Shuffle = line("M16 3h5v5M4 20L21 3M21 16v5h-5M15 15l6 6M4 4l5 5")
    val Repeat = line("M17 2l4 4-4 4M3 11V9a3 3 0 0 1 3-3h15M7 22l-4-4 4-4M21 13v2a3 3 0 0 1-3 3H3")
    /** A speech bubble with two text lines: the Lyrics toggle. */
    val Lyrics = line("M5 4h14a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1h-8l-5 4v-4H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM8 9h8M8 12.5h5")
    val Queue = line("M4 6h12M4 12h12M4 18h8M18 15v6l4-3z")

    /** Two bars: the reorder handle on an Up next row. */
    val DragHandle = line("M5 9h14M5 15h14")

    val More = solid(
        "M12 3.4a1.6 1.6 0 1 0 0 3.2 1.6 1.6 0 0 0 0-3.2zM12 10.4a1.6 1.6 0 1 0 0 3.2 1.6 1.6 0 0 0 0-3.2z" +
            "M12 17.4a1.6 1.6 0 1 0 0 3.2 1.6 1.6 0 0 0 0-3.2z",
    )
    val Check = line("M5 12.5l4.5 4.5L19 7.5", strokeWidth = 2.4f)

    /** 2×2 tiles: the artist grid view. */
    val GridView = line("M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z")
    /** Three rows with bullets: the list view. */
    val ListView = line("M9 6h12M9 12h12M9 18h12M4 6h.01M4 12h.01M4 18h.01", strokeWidth = 2.6f)

    /** Five dots joined by lines: the genre map. */
    val GraphView = line("M4 6a2 2 0 1 0 4 0 2 2 0 1 0-4 0zM16 5a2 2 0 1 0 4 0 2 2 0 1 0-4 0zM10 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0zM4 19a2 2 0 1 0 4 0 2 2 0 1 0-4 0zM16 18a2 2 0 1 0 4 0 2 2 0 1 0-4 0zM7.7 7.2l2.8 3.6M16.3 6.4l-3.2 4.2M10.7 13.6l-3.5 4M13.6 13.4l3 3")

    val Sort = line("M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4")
    val Refresh = line("M21 12a9 9 0 1 1-3-6.7L21 8M21 3v5h-5")
    val ChevronUp = line("M6 15l6-6 6 6")
    val ArrowUp = line("M12 19V5M5 12l7-7 7 7")
    val ArrowDown = line("M12 5v14M19 12l-7 7-7-7")
    val MusicNote = line("M9 18V5l11-2v13M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0zM20 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z")
    val Sparkle = line("M12 3l2.5 5.5L20 9l-4 4 1 6-5-3-5 3 1-6-4-4 5.5-.5z")
    val Rediscover = line("M3 12a9 9 0 1 0 3-6.7L3 8M3 3v5h5")
    val DeepCuts = line("M12 3v12M8 11l4 4 4-4M5 21h14")
    /** Three bars: the Stats entry beside the settings gear. */
    val BarChart = line("M5 21V11M12 21V4M19 21v-7")
    val Clock = line("M12 7v5l3 2M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18z")

    val Play = solid("M7 4l13 8-13 8z")
    val Pause = solid("M6 5h4v14H6zM14 5h4v14h-4z")
    val Previous = solid("M7 5h2v14H7zM20 5v14L10 12z")
    val Next = solid("M15 5h2v14h-2zM4 5v14l10-7z")
}
