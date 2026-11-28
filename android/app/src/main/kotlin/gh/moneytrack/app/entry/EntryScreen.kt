package gh.moneytrack.app.entry

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.CategoryChips
import gh.moneytrack.app.ui.FieldProblem
import gh.moneytrack.app.ui.kindFor
import gh.moneytrack.app.ui.ordered
import gh.moneytrack.app.ui.Spacing
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.Direction

/** Said when the route names an account the ledger no longer has. */
const val ACCOUNT_GONE = "This account is no longer in the ledger, so there is nothing to add to it."

/**
 * A full-screen destination for one entry. The fast path is the amount, what it was, done:
 * the account and the date are already set, and the keyboard opens on the figure.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun EntryScreen(viewModel: EntryViewModel, onClose: () -> Unit) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val account = state.account

    LaunchedEffect(state.isSaved) { if (state.isSaved) onClose() }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text("New entry")
                        if (account != null) {
                            Text(
                                "${account.name} · ${account.currency}",
                                style = MaterialTheme.typography.labelMedium,
                                color = MoneytrackTheme.palette.inkSecondary,
                            )
                        }
                    }
                },
                navigationIcon = {
                    IconButton(onClick = onClose) {
                        Icon(painterResource(R.drawable.ic_close), contentDescription = "Close without saving")
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        // Reading the account takes milliseconds, so until then the form is simply not drawn.
        // If it is gone or unreadable, say so here and leave closing to the person: a screen
        // that flashed and vanished would explain nothing.
        if (account == null) {
            val why = if (state.isAccountGone) ACCOUNT_GONE else state.accountFailure
            why?.let { message ->
                Text(
                    message,
                    style = MaterialTheme.typography.bodyLarge,
                    modifier = Modifier
                        .padding(padding)
                        .padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4)
                        .semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
            return@Scaffold
        }
        Column(
            Modifier
                .padding(padding)
                .fillMaxSize()
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C5),
        ) {
            AmountFigure(
                currency = account.currency,
                amount = state.fields.amount,
                problem = state.problems[EntryField.AMOUNT],
                onAmount = viewModel::setAmount,
            )
            DirectionChoice(state.fields.direction, viewModel::setDirection)
            CategorySection(state, viewModel::setCategory)
            val chosenName = state.categories.firstOrNull { it.id == state.fields.categoryId }?.name
            Column {
                TextField(
                    value = state.fields.label,
                    onValueChange = viewModel::setLabel,
                    label = { Text(if (chosenName == null) "What it was" else "What it was (optional)") },
                    placeholder = chosenName?.let { name -> { Text(name) } },
                    isError = EntryField.LABEL in state.problems,
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.Sentences,
                        imeAction = ImeAction.Next,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )
                FieldProblem(state.problems[EntryField.LABEL])
            }
            TextField(
                value = state.fields.counterparty,
                onValueChange = viewModel::setCounterparty,
                label = { Text("Who with (optional)") },
                singleLine = true,
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Words,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { viewModel.save() }),
                modifier = Modifier.fillMaxWidth(),
            )
            DateLine(state.fields, state.today, viewModel::setDate, viewModel::setExpected)
            state.saveFailure?.let { failure ->
                Text(
                    failure,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodyMedium,
                    // Said aloud as it appears: the Save button a TalkBack user just pressed
                    // gives no other sign that nothing was written.
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
            Button(
                onClick = viewModel::save,
                enabled = !state.isSaving,
                modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(
                    containerColor = MaterialTheme.colorScheme.secondary,
                    contentColor = MaterialTheme.colorScheme.onSecondary,
                ),
            ) { Text(if (state.isSaving) "Saving" else "Save entry") }
        }
    }
}

/**
 * The amount is the figure itself: a monumental tabular number on the ground, no box, with
 * an oxblood caret. The keyboard opens here.
 */
@Composable
private fun AmountFigure(currency: String, amount: String, problem: String?, onAmount: (String) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val palette = MoneytrackTheme.palette
    Column {
        Row(verticalAlignment = Alignment.Bottom) {
            Text(
                currency,
                style = MaterialTheme.typography.labelLarge,
                color = palette.inkSecondary,
                modifier = Modifier.padding(end = Spacing.C2, bottom = Spacing.C1),
            )
            BasicTextField(
                value = amount,
                onValueChange = onAmount,
                singleLine = true,
                textStyle = MaterialTheme.typography.displaySmall.copy(color = palette.ink),
                cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Next),
                decorationBox = { field ->
                    if (amount.isEmpty()) {
                        Text("0", style = MaterialTheme.typography.displaySmall, color = palette.inkMuted)
                    }
                    field()
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .focusRequester(focus)
                    .semantics {
                        contentDescription = "Amount in $currency"
                        if (problem != null) error(problem)
                    },
            )
        }
        HorizontalDivider(
            color = if (problem != null) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.outline,
        )
        FieldProblem(problem)
    }
}

/** The categories of the kind this entry is, under a plain label. */
@Composable
private fun CategorySection(state: EntryState, onChoose: (String?) -> Unit) {
    val byId = remember(state.categories) { state.categories.associateBy { it.id } }
    val ofKind = remember(state.categories, state.fields.direction) {
        ordered(state.categories, kindFor(state.fields.direction))
    }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        Text("Category", style = MaterialTheme.typography.labelLarge, modifier = Modifier.semantics { heading() })
        state.categoryFailure?.let { failure ->
            Text(failure, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error)
        }
        // Why the chip is already chosen, so a suggestion is never a silent filing.
        state.suggestionReason?.let { reason ->
            Text(
                reason,
                style = MaterialTheme.typography.bodyMedium,
                color = MoneytrackTheme.palette.inkSecondary,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        state.suggestionNotice?.let { notice ->
            Text(notice, style = MaterialTheme.typography.bodyMedium, color = MoneytrackTheme.palette.inkSecondary)
        }
        if (ofKind.isNotEmpty()) {
            CategoryChips(ofKind, byId, state.fields.categoryId, onChoose)
        }
    }
}

/** Out or In. Transfers between accounts wait for the pairing they need. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DirectionChoice(direction: Direction, onDirection: (Direction) -> Unit) {
    val choices = listOf(Direction.OUT to "Out", Direction.IN to "In")
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        choices.forEachIndexed { index, (value, text) ->
            SegmentedButton(
                selected = direction == value,
                onClick = { onDirection(value) },
                shape = SegmentedButtonDefaults.itemShape(index, choices.size),
            ) { Text(text) }
        }
    }
}

private val DAY = DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.UK)

/**
 * The date, defaulted to today, and whether the row has happened yet. A later day makes it
 * a planned entry that the forecast counts and the balance does not.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DateLine(
    fields: EntryFields,
    today: LocalDate,
    onDate: (LocalDate) -> Unit,
    onExpected: (Boolean) -> Unit,
) {
    var isPicking by rememberSaveable { mutableStateOf(false) }
    val palette = MoneytrackTheme.palette

    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                if (fields.date == today) "Today" else DAY.format(fields.date),
                style = MaterialTheme.typography.labelLarge,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = { isPicking = true }) { Text("Change date") }
        }
        // The whole line is the target, so the switch is not a 48dp island at the edge.
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = Spacing.TARGET)
                .toggleable(value = fields.isExpected, role = Role.Switch, onValueChange = onExpected),
        ) {
            Text("Still to happen", style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            Switch(checked = fields.isExpected, onCheckedChange = null)
        }
        Text(
            if (fields.isExpected) {
                "Planned: the outlook counts it, and the balance waits until it happens."
            } else {
                "Set a later date to make this a planned entry the outlook will count."
            },
            style = MaterialTheme.typography.bodyMedium,
            color = palette.inkSecondary,
        )
    }

    if (isPicking) {
        // The picker speaks in UTC midnights; the day it means is read back in UTC.
        val picker = rememberDatePickerState(
            initialSelectedDateMillis = fields.date.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli(),
        )
        DatePickerDialog(
            onDismissRequest = { isPicking = false },
            confirmButton = {
                TextButton(onClick = {
                    picker.selectedDateMillis?.let { millis ->
                        onDate(Instant.ofEpochMilli(millis).atZone(ZoneOffset.UTC).toLocalDate())
                    }
                    isPicking = false
                }) { Text("Use this date") }
            },
            dismissButton = { TextButton(onClick = { isPicking = false }) { Text("Cancel") } },
        ) { DatePicker(state = picker) }
    }
}
