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
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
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
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.CategoryChips
import gh.moneytrack.app.ui.FieldProblem
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.kindFor
import gh.moneytrack.app.ui.kindName
import gh.moneytrack.app.ui.noteButton
import gh.moneytrack.app.ui.ordered
import gh.moneytrack.app.ui.signedText
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.TransactionDto
import uniffi.mt_ffi.TxStatus

/** Said when the route names an account the ledger no longer has. */
const val ACCOUNT_GONE = "This account is no longer in the ledger, so there is nothing to add to it."

/** Said when the row opened for changing is gone. */
const val ROW_GONE = "This entry is no longer in the ledger, so there is nothing to change."

/** Said when the row opened for changing is a move or a correction, which change elsewhere. */
const val ROW_ELSEWHERE = "A move or a balance correction is changed from the ledger, not here. Close this and tap it there."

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
                        Text(if (state.isEditing) "Change entry" else "New entry")
                        if (account != null) {
                            Text(
                                "${account.name} · ${account.currency}",
                                style = MaterialTheme.typography.labelMedium,
                                color = MoneytrackTheme.palette.ink2,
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
        if (account == null || !state.isReady) {
            val why = when {
                state.isAccountGone -> ACCOUNT_GONE
                state.isRowGone -> ROW_GONE
                state.isRowElsewhere -> ROW_ELSEWHERE
                else -> state.accountFailure
            }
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
                // A change is usually to the words or the day: no keyboard over them.
                isFocusedAtStart = !state.isEditing,
            )
            // A row does not become a move by editing: a move changes two accounts.
            DirectionChoice(state.fields, viewModel::setDirection, viewModel::setMove.takeUnless { state.isEditing })
            if (state.fields.isMove) {
                MoveSection(state, viewModel::setToAccount)
            } else {
                CategorySection(state, viewModel::setCategory)
            }
            val chosenName = if (state.fields.isMove) {
                state.moveTargets.firstOrNull { it.id == state.fields.toAccountId }?.name?.let { "To $it" }
            } else {
                state.categories.firstOrNull { it.id == state.fields.categoryId }?.name
            }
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
            if (!state.fields.isMove) TextField(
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
                colors = noteButton(),
            ) {
                Text(
                    when {
                        state.isSaving -> "Saving"
                        state.isEditing -> "Save changes"
                        state.fields.isMove -> "Save move"
                        else -> "Save entry"
                    },
                )
            }
            state.editing?.let { row -> DeleteEntry(row, isEnabled = !state.isSaving, onDelete = viewModel::delete) }
        }
    }
}

/**
 * The amount is the figure itself: a monumental Bodoni number on the paper, no box, with a gold
 * caret. Long figures step down a size so they stay on one line. The keyboard opens here.
 */
@Composable
private fun AmountFigure(
    currency: String,
    amount: String,
    problem: String?,
    onAmount: (String) -> Unit,
    isFocusedAtStart: Boolean = true,
) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (isFocusedAtStart) focus.requestFocus() }
    val palette = MoneytrackTheme.palette
    Column {
        Row(verticalAlignment = Alignment.Bottom) {
            Text(
                currency,
                style = MaterialTheme.typography.labelLarge.copy(fontSize = 18.sp, letterSpacing = 0.04.em),
                color = palette.ink3,
                modifier = Modifier.padding(end = Spacing.C2, bottom = Spacing.C2),
            )
            val figureStyle = if (amount.length > LONG_FIGURE) MaterialTheme.typography.displaySmall else MaterialTheme.typography.displayMedium
            BasicTextField(
                value = amount,
                onValueChange = onAmount,
                singleLine = true,
                textStyle = figureStyle.copy(color = palette.ink),
                cursorBrush = SolidColor(palette.gold),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Next),
                decorationBox = { field ->
                    if (amount.isEmpty()) {
                        Text("0", style = figureStyle, color = palette.ink3)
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

/** Deletes the row being changed, after asking: nothing undoes it. */
@Composable
private fun DeleteEntry(row: TransactionDto, isEnabled: Boolean, onDelete: () -> Unit) {
    var isConfirming by rememberSaveable { mutableStateOf(false) }
    OutlinedButton(
        onClick = { isConfirming = true },
        enabled = isEnabled,
        colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error),
        modifier = Modifier.fillMaxWidth(),
    ) { Text("Delete entry") }
    if (isConfirming) {
        AlertDialog(
            onDismissRequest = { isConfirming = false },
            title = { Text(DELETE_QUESTION) },
            text = { Text(deleteDetail(row.label, signedText(row.amount, row.direction), isPlanned = row.status == TxStatus.PENDING)) },
            confirmButton = {
                TextButton(onClick = { isConfirming = false; onDelete() }) {
                    Text("Delete entry", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { isConfirming = false }) { Text("Keep it") } },
        )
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
        // Why the chip is chosen, so a suggestion is never a silent filing; or where it is filed.
        state.categoryLine?.let { line ->
            Text(
                line,
                style = MaterialTheme.typography.bodyMedium,
                color = MoneytrackTheme.palette.ink2,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        state.suggestionNotice?.let { notice ->
            Text(notice, style = MaterialTheme.typography.bodyMedium, color = MoneytrackTheme.palette.ink2)
        }
        if (ofKind.isNotEmpty()) {
            CategoryChips(ofKind, byId, state.fields.categoryId, onChoose)
        }
    }
}

/** Out, In, or a move between two of the person's own accounts. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DirectionChoice(fields: EntryFields, onDirection: (Direction) -> Unit, onMove: (() -> Unit)?) {
    val choices = if (onMove == null) listOf("Out", "In") else listOf("Out", "In", "Move")
    val selected = when {
        fields.isMove -> 2
        fields.direction == Direction.IN -> 1
        else -> 0
    }
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        choices.forEachIndexed { index, text ->
            SegmentedButton(
                selected = index == selected,
                onClick = {
                    when (index) {
                        0 -> onDirection(Direction.OUT)
                        1 -> onDirection(Direction.IN)
                        else -> onMove?.invoke()
                    }
                },
                shape = SegmentedButtonDefaults.itemShape(index, choices.size),
            ) { Text(text) }
        }
    }
}

/**
 * Where a move goes: the person's other accounts in this currency, one to pick. With none,
 * says what is missing rather than offering an empty list.
 */
@Composable
private fun MoveSection(state: EntryState, onPick: (String) -> Unit) {
    val palette = MoneytrackTheme.palette
    Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
        Text("To", style = MaterialTheme.typography.labelLarge, modifier = Modifier.semantics { heading() })
        if (state.moveTargets.isEmpty()) {
            Text(
                "A move needs a second account in ${state.account?.currency.orEmpty()}. Open one from the ledger first.",
                style = MaterialTheme.typography.bodyMedium,
                color = palette.ink2,
            )
        }
        state.moveTargets.forEach { target ->
            val isChosen = target.id == state.fields.toAccountId
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = Spacing.TARGET)
                    .selectable(selected = isChosen, role = Role.RadioButton, onClick = { onPick(target.id) }),
            ) {
                RadioButton(selected = isChosen, onClick = null)
                Text(target.name, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(start = Spacing.C3).weight(1f))
                Text(kindName(target.kind), style = MaterialTheme.typography.bodyMedium, color = palette.ink3)
            }
        }
        FieldProblem(state.problems[EntryField.TO_ACCOUNT])
        Text(
            "Between your own accounts, so it is not counted as spending.",
            style = MaterialTheme.typography.bodyMedium,
            color = palette.ink2,
        )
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
            color = palette.ink2,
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

/** Past this many characters the figure being typed steps down from entry size to hero size. */
private const val LONG_FIGURE = 7
