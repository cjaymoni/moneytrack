package gh.moneytrack.app.plans

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDefaults
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

/** One choice from a list, as the platform's exposed dropdown. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun <T> Picker(label: String, options: List<T>, chosen: T, name: (T) -> String, onChoose: (T) -> Unit, modifier: Modifier = Modifier) {
    var isOpen by rememberSaveable { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = isOpen, onExpandedChange = { isOpen = it }, modifier = modifier) {
        OutlinedTextField(
            value = name(chosen),
            onValueChange = {},
            readOnly = true,
            singleLine = true,
            label = { Text(label) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = isOpen) },
            modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
        )
        ExposedDropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }) {
            options.forEach { option ->
                DropdownMenuItem(
                    text = { Text(name(option)) },
                    onClick = {
                        onChoose(option)
                        isOpen = false
                    },
                )
            }
        }
    }
}

/**
 * A date, shown in words and changed with the platform's date picker. [onClear], when given,
 * offers to take the date away again.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun DateField(
    label: String,
    day: LocalDate?,
    words: (LocalDate) -> String,
    onDay: (LocalDate) -> Unit,
    onClear: (() -> Unit)? = null,
    earliest: LocalDate? = null,
) {
    var isPicking by rememberSaveable { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("$label: ${day?.let(words) ?: "none"}", modifier = Modifier.weight(1f))
        TextButton(onClick = { isPicking = true }) { Text(if (day == null) "Set" else "Change") }
        if (day != null && onClear != null) TextButton(onClick = onClear) { Text("Clear") }
    }
    if (!isPicking) return
    // The picker speaks in UTC midnights; the day it means is read back in UTC.
        val picker = rememberDatePickerState(
        initialSelectedDateMillis = (day ?: LocalDate.now()).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli(),
        selectableDates = earliest?.let(::OnOrAfter) ?: DatePickerDefaults.AllDates,
    )
    DatePickerDialog(
        onDismissRequest = { isPicking = false },
        confirmButton = {
            TextButton(onClick = {
                picker.selectedDateMillis?.let { millis -> onDay(Instant.ofEpochMilli(millis).atZone(ZoneOffset.UTC).toLocalDate()) }
                isPicking = false
            }) { Text("Use this date") }
        },
        dismissButton = { TextButton(onClick = { isPicking = false }) { Text("Cancel") } },
    ) { DatePicker(state = picker) }
}

/** The picker offers only days on or after [earliest]; the store refuses the rest anyway. */
@OptIn(ExperimentalMaterial3Api::class)
private class OnOrAfter(private val earliest: LocalDate) : SelectableDates {
    private val first = earliest.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()

    override fun isSelectableDate(utcTimeMillis: Long): Boolean = utcTimeMillis >= first

    override fun isSelectableYear(year: Int): Boolean = year >= earliest.year
}

