package dev.dickey.stereo.ui.stats

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import dev.dickey.stereo.ui.components.QuietButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.stats.RangeChoice
import dev.dickey.stereo.stats.StatsFormat
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

/**
 * The calendar chip's sheet: quick ranges, a year row, the twelve months of the chosen year and From/To dates.
 * Years and months before the first play (or after today) are disabled; "History starts <date>" sits on top.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RangeSheet(ui: StatsUi, onDismiss: () -> Unit, onPick: (RangeChoice) -> Unit) {
    val today = ui.today
    val first = ui.coverage?.firstPlayDay ?: ui.summary?.historyStarts
    val years = StatsFormat.enabledYears(first, today)
    var year by remember { mutableStateOf((ui.range as? RangeChoice.Month)?.year ?: (ui.range as? RangeChoice.Year)?.year ?: today.year) }
    var from by remember { mutableStateOf((ui.range as? RangeChoice.Custom)?.from ?: today.minusDays(29)) }
    var to by remember { mutableStateOf((ui.range as? RangeChoice.Custom)?.to ?: today) }
    var editing by remember { mutableStateOf<String?>(null) }

    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = Background) {
        Column(Modifier.navigationBarsPadding().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("Pick a range", fontSize = 20.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
            if (first != null) Caption("History starts ${StatsFormat.dayName(first, today)}${if (LocalDate.parse(first).year != today.year) "" else ""}")
            Caption("Quick ranges", Modifier.padding(top = 6.dp))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                RangeChoice.quickChips.forEach { (label, r) -> Chip(label, selected = ui.range == r, onClick = { onPick(r) }) }
            }
            Caption("Year", Modifier.padding(top = 6.dp))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                val all = ((first?.take(4)?.toIntOrNull() ?: today.year)..today.year).toList().reversed()
                all.forEach { y ->
                    val on = y in years
                    Chip("$y", selected = ui.range == RangeChoice.Year(y), dim = !on, onClick = { if (on) { year = y; onPick(RangeChoice.Year(y)) } })
                }
            }
            Caption("Month in $year", Modifier.padding(top = 6.dp))
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                (1..12).forEach { m ->
                    val on = StatsFormat.monthEnabled(year, m, first, today)
                    Chip(StatsFormat.monthShort(m), selected = ui.range == RangeChoice.Month(year, m), dim = !on, onClick = { if (on) onPick(RangeChoice.Month(year, m)) })
                }
            }
            Caption("Dates", Modifier.padding(top = 6.dp))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                StatButton("From ${StatsFormat.dayName(from.toString(), today)}", { editing = "from" })
                StatButton("To ${StatsFormat.dayName(to.toString(), today)}", { editing = "to" })
            }
            StatButton("Show these dates", { onPick(RangeChoice.Custom(minOf(from, to), maxOf(from, to))) }, primary = true)
        }
    }
    editing?.let { which ->
        val start = LocalDate.parse(first ?: today.toString())
        val state = rememberDatePickerState(
            initialSelectedDateMillis = (if (which == "from") from else to).atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli(),
            selectableDates = object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long): Boolean {
                    val d = Instant.ofEpochMilli(utcTimeMillis).atZone(ZoneOffset.UTC).toLocalDate()
                    return !d.isBefore(start) && !d.isAfter(today)
                }
            },
        )
        DatePickerDialog(
            onDismissRequest = { editing = null },
            confirmButton = {
                QuietButton(onClick = {
                    state.selectedDateMillis?.let { ms ->
                        val d = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                        if (which == "from") from = d else to = d
                    }
                    editing = null
                }) { Text("OK") }
            },
            dismissButton = { QuietButton(onClick = { editing = null }) { Text("Cancel", color = TextMuted) } },
        ) { DatePicker(state) }
    }
}
