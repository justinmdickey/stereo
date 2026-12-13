package dev.dickey.stereo.ui.components

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextSecondary

/** Shelf cells: 104 dp minimum (3 columns on a phone; Library-sized 150 dp felt too big, Justin 12-08), 16 dp page margin, 12 dp gaps. */
val ShelfMinCell = 104.dp
val ShelfGap = 12.dp
val ShelfMargin = 16.dp

/** How many shelf columns fit in [width] (page margins already removed). */
fun shelfColumns(widthDp: Float): Int = ((widthDp + ShelfGap.value) / (ShelfMinCell.value + ShelfGap.value)).toInt().coerceAtLeast(1)

/**
 * A shelf: header (title, one reason line, optional action), then a wrapping grid in the Library's cell size, [rows]
 * rows until "Show more" expands it in place. Never scrolls sideways. Tiles are drawn by [tile] in a cell of
 * the column width.
 */
@Composable
fun <T> Shelf(
    title: String,
    items: List<T>,
    key: String = title,
    subtitle: String? = null,
    rows: Int = 1,
    action: String? = null,
    onAction: () -> Unit = {},
    modifier: Modifier = Modifier,
    tile: @Composable (T) -> Unit,
) {
    var expanded by rememberSaveable(key) { mutableStateOf(false) }
    Column(modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().padding(start = ShelfMargin, end = 4.dp, top = 24.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { contentDescription = title })
                if (!subtitle.isNullOrBlank()) Text(subtitle, fontSize = 12.sp, color = TextMuted, modifier = Modifier.padding(top = 2.dp))
            }
            if (action != null) Text(
                action, color = TextSecondary, fontSize = 13.sp,
                modifier = Modifier.heightIn(min = 44.dp).clickable(onClickLabel = "Show all", onClick = onAction).padding(horizontal = 12.dp, vertical = 12.dp),
            )
        }
        BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = ShelfMargin)) {
            val cols = shelfColumns(maxWidth.value)
            val fit = cols * rows
            val shown = if (expanded) items else items.take(fit)
            Column(verticalArrangement = Arrangement.spacedBy(ShelfGap)) {
                shown.chunked(cols).forEach { line ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(ShelfGap)) {
                        line.forEach { Box(Modifier.weight(1f)) { tile(it) } }
                        repeat(cols - line.size) { Box(Modifier.weight(1f)) {} }
                    }
                }
                if (items.size > fit) TextButton(onClick = { expanded = !expanded }, modifier = Modifier.heightIn(min = 44.dp)) {
                    Text(if (expanded) "Show less" else "Show more", color = AccentText)
                }
            }
        }
    }
}
