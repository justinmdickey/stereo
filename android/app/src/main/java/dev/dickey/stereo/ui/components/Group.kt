package dev.dickey.stereo.ui.components

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.RowScope
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ButtonColors
import androidx.compose.ui.unit.constrainWidth
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Track
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.BorderStroke
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.OutlinedButton
import androidx.compose.ui.layout.layout
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.shape.RoundedCornerShape
import dev.dickey.stereo.ui.theme.Hairline
import dev.dickey.stereo.ui.theme.Surface

/*
 * The lifted group every section and list stands on (docs/design.md, "Groups"): [Surface], radius 14, 12 dp from the screen's
 * edges, a 1 dp hairline around it and between its rows. [RowGroup] is for a few rows, [groupItem] for the rows of a lazy list.
 */

val GroupRadius: Dp = 14.dp
val GroupMargin: Dp = 12.dp

/** The fill and the line around it, for a group that is one block. */
fun Modifier.group(fill: Color = Surface, line: Color = Hairline): Modifier = groupItem(0, 1, fill, line)

/** Rows on one group; the lines between them follow the rows that are there, so a hidden row leaves no double line. */
@Composable
fun RowGroup(modifier: Modifier = Modifier, fill: Color = Surface, line: Color = Hairline, content: @Composable () -> Unit) {
    // y of the line above every row but the first
    val cuts = androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(emptyList<Int>()) }
    Layout(
        content,
        modifier.group(fill, line).drawWithContent {
            drawContent()
            val w = 1.dp.toPx()
            cuts.value.forEach { y -> drawLine(line, Offset(0f, y + w / 2), Offset(size.width, y + w / 2), w) }
        },
    ) { measurables, constraints ->
        val gap = 1.dp.roundToPx()
        val rows = measurables.map { it.measure(constraints.copy(minHeight = 0, maxHeight = androidx.compose.ui.unit.Constraints.Infinity)) }.filter { it.height > 0 }
        val height = rows.sumOf { it.height } + gap * (rows.size - 1).coerceAtLeast(0)
        layout(constraints.constrainWidth(rows.maxOfOrNull { it.width } ?: 0), height) {
            var y = 0
            val at = mutableListOf<Int>()
            rows.forEachIndexed { i, r ->
                if (i > 0) { at += y; y += gap }
                r.placeRelative(0, y)
                y += r.height
            }
            cuts.value = at
        }
    }
}

/** Row [index] of [count] in a lazy list, drawn as its slice of one group: the first and last row carry the round corners. */
fun Modifier.groupItem(index: Int, count: Int, fill: Color = Surface, line: Color = Hairline): Modifier = groupItem(index == 0, index == count - 1, fill, line)

fun Modifier.groupItem(first: Boolean, last: Boolean, fill: Color = Surface, line: Color = Hairline): Modifier {
    val top = if (first) GroupRadius else 0.dp
    val bottom = if (last) GroupRadius else 0.dp
    return clip(RoundedCornerShape(top, top, bottom, bottom)).background(fill).drawWithContent {
        drawContent()
        val w = 1.dp.toPx()
        val r = GroupRadius.toPx()
        // The outline of the whole group, moved so that only this row's part of it falls inside the clip.
        val y0 = if (first) w / 2 else -2 * r
        val y1 = if (last) size.height - w / 2 else size.height + 2 * r
        drawRoundRect(line, Offset(w / 2, y0), Size(size.width - w, y1 - y0), CornerRadius(r - w / 2), Stroke(w))
        if (!last) drawLine(line, Offset(0f, size.height - w / 2), Offset(size.width, size.height - w / 2), w)
    }
}

/** [groupItem] with the group's side margin. */
fun Modifier.groupRow(index: Int, count: Int): Modifier = padding(horizontal = GroupMargin).groupItem(index, count)

/**
 * [groupItem] for a list whose own side padding is [inset]: the group reaches out to the usual [GroupMargin].
 */
fun Modifier.groupRowIn(inset: Dp, index: Int, count: Int): Modifier = layout { m, c ->
    val out = (inset - GroupMargin).roundToPx()
    val p = m.measure(c.copy(minWidth = 0, maxWidth = c.maxWidth + 2 * out))
    layout(c.maxWidth, p.height) { p.place(-out, 0) }
}.groupItem(index, count)

/** A button on the page itself ("Try again", "Requests"): an outline, so it reads as one. */
@Composable
fun LineButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier) =
    OutlinedButton(onClick, modifier, border = BorderStroke(1.dp, Track)) { Text(text, color = AccentText) }

/** The quiet button of a dialog or a bar (Cancel, Close, Save): an outline, so it reads as a button; its text says its colour. */
@Composable
fun QuietButton(
    onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true,
    colors: ButtonColors = ButtonDefaults.outlinedButtonColors(), content: @Composable RowScope.() -> Unit,
) = OutlinedButton(onClick, modifier, enabled, colors = colors, border = BorderStroke(1.dp, Track), contentPadding = PaddingValues(horizontal = 16.dp), content = content)

/** The mark of a row that opens a page. */
@Composable
fun Chevron(modifier: Modifier = Modifier) = Icon(StereoIcons.ChevronRight, contentDescription = null, tint = TextMuted, modifier = modifier.size(20.dp))
