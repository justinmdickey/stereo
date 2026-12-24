package dev.dickey.stereo.ui.settings

import dev.dickey.stereo.ui.theme.Surface
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import dev.dickey.stereo.ui.components.QuietButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.R
import dev.dickey.stereo.ui.components.GroupMargin
import dev.dickey.stereo.ui.components.RowGroup
import dev.dickey.stereo.ui.components.StereoSwitch
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.AccentColor
import dev.dickey.stereo.ui.theme.AccentState
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track

/*
 * The suite settings standard: ten row types and the section card. Presentation only, no storage. Copy this file as is into
 * another app (it needs the theme tokens Accent, OnAccent, Surface, Raised, Track, TextPrimary/Secondary/Muted, a chevron
 * drawable and a themed switch). Rules: one line per row (a second line only for state), a hairline around the card and between
 * rows, no leading icons, no paragraphs; explanations go into pickers and dialogs.
 */

/** A server's state as the dot and the status line show it. */
enum class ServerStatus(val line: String) {
    Connected("Connected"),
    CantConnect("Can't connect"),
    NotSet("Not set"),
    Checking("Checking…"),
}

/** One section: a muted capitals label on the page, then the rows on one lifted group. */
@Composable
fun SettingsSection(title: String, content: @Composable () -> Unit) {
    Text(
        title.uppercase(), color = TextMuted, fontSize = 12.sp, fontWeight = FontWeight.Medium, letterSpacing = 1.sp,
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 4.dp),
    )
    RowGroup(Modifier.padding(horizontal = GroupMargin).fillMaxWidth(), content = content)
}

/** The screen header: 48 dp, the title in 18 sp bold, a back arrow when the screen was pushed. */
@Composable
fun SettingsHeader(title: String, onBack: (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth().height(48.dp).padding(end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        if (onBack != null) {
            Box(Modifier.size(48.dp).clickable(onClick = onBack).semantics { contentDescription = "Back"; role = Role.Button }, contentAlignment = Alignment.Center) {
                Icon(StereoIcons.Back, contentDescription = null, tint = TextPrimary, modifier = Modifier.size(24.dp))
            }
        } else Spacer(Modifier.width(16.dp))
        Text(title, color = TextPrimary, fontSize = 18.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** The shared row frame: min 56 dp (72 with a second line), 16 dp sides, the whole row ripples. [second] is state only. */
@Composable
private fun RowFrame(
    title: String, second: String? = null, secondIsError: Boolean = false, titleColor: Color = TextPrimary,
    titleWeight: FontWeight = FontWeight.Normal, onClick: (() -> Unit)? = null, trailing: (@Composable () -> Unit)? = null,
) {
    val line = second?.takeIf { it.isNotEmpty() }
    Row(
        Modifier.fillMaxWidth().heightIn(min = if (line != null) 72.dp else 56.dp)
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = titleColor, fontSize = 16.sp, lineHeight = 24.sp, fontWeight = titleWeight, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (line != null) {
                Text(line, color = if (secondIsError) MaterialTheme.colorScheme.error else TextSecondary, fontSize = 14.sp, lineHeight = 20.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (trailing != null) { Spacer(Modifier.width(12.dp)); trailing() }
    }
}

@Composable
private fun Chevron() {
    Icon(painterResource(R.drawable.ic_chevron_right), contentDescription = null, tint = TextMuted, modifier = Modifier.padding(start = 4.dp).size(20.dp))
}

@Composable
private fun Value(text: String) {
    Text(text, color = TextSecondary, fontSize = 14.sp, lineHeight = 20.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 160.dp))
}

/** Title and a switch; the whole row flips it. Disabled = muted title. */
@Composable
fun ToggleRow(title: String, checked: Boolean, enabled: Boolean = true, second: String? = null, onChange: (Boolean) -> Unit) {
    RowFrame(title, second, titleColor = if (enabled) TextPrimary else TextMuted, onClick = if (enabled) ({ onChange(!checked) }) else null) {
        StereoSwitch(
            checked = checked, onCheckedChange = if (enabled) onChange else null, enabled = enabled,
            colors = SwitchDefaults.colors(
                checkedTrackColor = Accent, checkedThumbColor = OnAccent, checkedBorderColor = Color.Transparent,
                uncheckedTrackColor = Track, uncheckedThumbColor = TextSecondary, uncheckedBorderColor = Color.Transparent,
                disabledCheckedTrackColor = Track, disabledCheckedThumbColor = TextMuted, disabledCheckedBorderColor = Color.Transparent,
                disabledUncheckedTrackColor = Track, disabledUncheckedThumbColor = TextMuted, disabledUncheckedBorderColor = Color.Transparent,
            ),
        )
    }
}

/** One of N: the current value and a chevron; open [PickerDialog]. */
@Composable
fun ChoiceRow(title: String, value: String, enabled: Boolean = true, second: String? = null, onClick: () -> Unit) {
    RowFrame(title, second, titleColor = if (enabled) TextPrimary else TextMuted, onClick = if (enabled) onClick else null) {
        Row(verticalAlignment = Alignment.CenterVertically) { Value(value); Chevron() }
    }
}

/** A live slider: title and value (with its unit) on the first line, the slider underneath. */
@Composable
fun SliderRow(
    title: String, valueText: String, value: Float, range: ClosedFloatingPointRange<Float>, steps: Int = 0,
    enabled: Boolean = true, onChange: (Float) -> Unit,
) {
    Column(Modifier.fillMaxWidth()) {
        RowFrame(title, titleColor = if (enabled) TextPrimary else TextMuted) { Value(valueText) }
        Slider(
            value = value, onValueChange = onChange, enabled = enabled, valueRange = range, steps = steps,
            colors = SliderDefaults.colors(thumbColor = AccentText, activeTrackColor = AccentText, inactiveTrackColor = Track),
            modifier = Modifier.padding(horizontal = 16.dp).height(40.dp),
        )
    }
}

/** A one-field editor: the value on the right ("Set" / "Not set" for secrets), a chevron; open [EditDialog]. */
@Composable
fun TextRow(title: String, value: String, onClick: () -> Unit) {
    RowFrame(title, onClick = onClick) { Row(verticalAlignment = Alignment.CenterVertically) { Value(value); Chevron() } }
}

/** Pushes a sub-screen: an optional count or value and a chevron. */
@Composable
fun OpenRow(title: String, value: String? = null, onClick: () -> Unit) {
    RowFrame(title, onClick = onClick) { Row(verticalAlignment = Alignment.CenterVertically) { if (value != null) Value(value); Chevron() } }
}

/** A server: its name, the host (and user) as the second line, a status dot and a chevron; opens the Server screen. */
@Composable
fun ServerRow(name: String, host: String, status: ServerStatus, onClick: () -> Unit) {
    RowFrame(name, host, onClick = onClick) { Row(verticalAlignment = Alignment.CenterVertically) { StatusDot(status); Spacer(Modifier.width(8.dp)); Chevron() } }
}

/** Does it now. Accent title, or red with [destructive] (then it must confirm first, see [ConfirmDialog]). */
@Composable
fun ActionRow(title: String, second: String? = null, secondIsError: Boolean = false, destructive: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    RowFrame(
        title, second, secondIsError,
        titleColor = when { !enabled -> TextMuted; destructive -> MaterialTheme.colorScheme.error; else -> AccentText },
        titleWeight = FontWeight.Medium, onClick = if (enabled) onClick else null,
    )
}

/** Read-only: muted title, the value in primary text, no ripple. */
@Composable
fun InfoRow(title: String, value: String) {
    RowFrame(title, titleColor = TextSecondary) {
        Text(value, color = TextPrimary, fontSize = 14.sp, lineHeight = 20.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 200.dp))
    }
}

/** Eight swatches edge to edge; applies at once. Pass [onPick] to save and redraw. */
@Composable
fun AccentRow(onPick: (Int) -> Unit) {
    val current = AccentState.argb
    Column(Modifier.fillMaxWidth()) {
        Box(Modifier.heightIn(min = 40.dp).padding(horizontal = 16.dp).padding(top = 8.dp), contentAlignment = Alignment.CenterStart) {
            Text("Accent", color = TextPrimary, fontSize = 16.sp, lineHeight = 24.sp)
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp), horizontalArrangement = Arrangement.SpaceBetween) {
            AccentColor.SWATCHES.forEach { (name, argb) ->
                val on = argb == current
                // 40 dp, or an eighth of the row where eight of those don't fit (a 360 dp phone).
                Box(
                    Modifier.weight(1f, fill = false).widthIn(max = 40.dp).fillMaxWidth().aspectRatio(1f).clip(CircleShape)
                        .then(if (on) Modifier.border(2.dp, TextPrimary, CircleShape) else Modifier)
                        .padding(5.dp).clip(CircleShape).background(Color(argb))
                        .semantics { contentDescription = if (on) "$name, selected" else name; role = Role.RadioButton; selected = on }
                        .clickable { onPick(argb) },
                    contentAlignment = Alignment.Center,
                ) {
                    if (on) Icon(StereoIcons.Check, contentDescription = null, tint = Color(AccentColor.onAccent(argb)), modifier = Modifier.size(20.dp))
                }
            }
        }
    }
}

/** 8 dp: filled green = connected, filled red = can't connect, hollow ring = not set, a dim fill while checking. */
@Composable
fun StatusDot(status: ServerStatus, modifier: Modifier = Modifier) {
    val base = modifier.size(8.dp).clip(CircleShape)
    when (status) {
        ServerStatus.Connected -> Box(base.background(dev.dickey.stereo.ui.theme.Success))
        ServerStatus.CantConnect -> Box(base.background(MaterialTheme.colorScheme.error))
        ServerStatus.NotSet -> Box(base.border(1.5.dp, Track, CircleShape))
        ServerStatus.Checking -> Box(base.background(TextMuted))
    }
}

// ---- dialogs ----

/** Radio list: the title is the row's title, [note] is the one sentence of help, a tap picks and closes. */
@Composable
fun <T> PickerDialog(title: String, options: List<T>, selected: T, label: (T) -> String, onPick: (T) -> Unit, onDismiss: () -> Unit, note: String? = null) {
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = Raised, shape = RoundedCornerShape(12.dp),
        title = { Text(title, fontSize = 18.sp, fontWeight = FontWeight.Bold) },
        text = {
            Column {
                if (note != null) Text(note, color = TextSecondary, fontSize = 14.sp, modifier = Modifier.padding(bottom = 8.dp))
                options.forEach { o ->
                    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { onPick(o); onDismiss() }, verticalAlignment = Alignment.CenterVertically) {
                        RadioButton(selected = o == selected, onClick = null, colors = RadioButtonDefaults.colors(selectedColor = AccentText))
                        Text(label(o), Modifier.padding(start = 12.dp))
                    }
                }
            }
        },
        confirmButton = { QuietButton(onClick = onDismiss) { Text("Cancel", color = TextSecondary) } },
    )
}

/** One field, Save / Cancel, an optional Remove. [note] is the one sentence of help. */
@Composable
fun EditDialog(
    title: String, initial: String, label: String, note: String? = null, secret: Boolean = false, placeholder: String? = null,
    remove: (() -> Unit)? = null, onSave: (String) -> Unit, onDismiss: () -> Unit,
) {
    var text by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = Raised, shape = RoundedCornerShape(12.dp),
        title = { Text(title, fontSize = 18.sp, fontWeight = FontWeight.Bold) },
        text = {
            Column {
                if (note != null) Text(note, color = TextSecondary, fontSize = 14.sp, modifier = Modifier.padding(bottom = 12.dp))
                SettingsField(text, { text = it }, label, placeholder = placeholder, secret = secret)
            }
        },
        confirmButton = { QuietButton(onClick = { onSave(text); onDismiss() }, enabled = text.isNotBlank()) { Text("Save", color = AccentText) } },
        dismissButton = {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (remove != null) QuietButton(onClick = { remove(); onDismiss() }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
                QuietButton(onClick = onDismiss) { Text("Cancel", color = TextSecondary) }
            }
        },
    )
}

/** The title is the question, one sentence of consequence, a red button repeating the verb, Cancel. */
@Composable
fun ConfirmDialog(title: String, text: String, confirm: String, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = Raised, shape = RoundedCornerShape(12.dp),
        title = { Text(title, fontSize = 18.sp, fontWeight = FontWeight.Bold) }, text = { Text(text, color = TextSecondary, fontSize = 14.sp) },
        confirmButton = { QuietButton(onClick = { onDismiss(); onConfirm() }) { Text(confirm, color = MaterialTheme.colorScheme.error) } },
        dismissButton = { QuietButton(onClick = onDismiss) { Text("Cancel", color = TextSecondary) } },
    )
}

/** Outlined field: Surface fill, Track border, accent border on focus, 10 dp radius, 56 dp tall. The label is the vocabulary word only. */
@Composable
fun SettingsField(
    value: String, onChange: (String) -> Unit, label: String, modifier: Modifier = Modifier, placeholder: String? = null,
    secret: Boolean = false, keyboard: androidx.compose.foundation.text.KeyboardOptions = androidx.compose.foundation.text.KeyboardOptions.Default,
) {
    OutlinedTextField(
        value = value, onValueChange = onChange, singleLine = true, label = { Text(label) },
        placeholder = placeholder?.let { { Text(it, color = TextMuted) } },
        visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = keyboard, shape = RoundedCornerShape(10.dp),
        colors = OutlinedTextFieldDefaults.colors(
            focusedContainerColor = Surface, unfocusedContainerColor = Surface, unfocusedBorderColor = Track, focusedBorderColor = AccentText,
            focusedLabelColor = AccentText, cursorColor = AccentText,
        ),
        modifier = modifier.fillMaxWidth().heightIn(min = 56.dp),
    )
}

/** The one primary button of a Server screen: an accent pill, 34 dp tall inside a 48 dp target. */
@Composable
fun PillButton(text: String, enabled: Boolean = true, wide: Boolean = true, onClick: () -> Unit) {
    val width = if (wide) Modifier.fillMaxWidth() else Modifier
    Box(width.heightIn(min = 48.dp), contentAlignment = Alignment.Center) {
        Box(
            width.height(34.dp).clip(RoundedCornerShape(17.dp))
                .background(if (enabled) Accent else Track).then(if (enabled) Modifier.clickable(onClick = onClick) else Modifier)
                .padding(horizontal = if (wide) 0.dp else 20.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(text, color = if (enabled) OnAccent else TextMuted, fontSize = 14.sp, fontWeight = FontWeight.Medium)
        }
    }
}
