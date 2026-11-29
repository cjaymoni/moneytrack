package gh.moneytrack.app.plans

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.insights.Choice
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.ReportOr
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.CategoryChips
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.kindFor
import gh.moneytrack.app.ui.ordered
import gh.moneytrack.app.ui.signedText
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.RecurrenceFreq
import uniffi.mt_ffi.RecurringViewDto

private val LONG_DATE = DateTimeFormatter.ofPattern("EEEE d MMMM yyyy", Locale.UK)

private fun unitName(freq: RecurrenceFreq, interval: Int): String {
    val one = when (freq) {
        RecurrenceFreq.DAILY -> "day"
        RecurrenceFreq.WEEKLY -> "week"
        RecurrenceFreq.MONTHLY -> "month"
        RecurrenceFreq.YEARLY -> "year"
    }
    return if (interval == 1) one else "${one}s"
}

/** Regular payments: things that happen on a schedule, written ahead as planned rows. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RecurringScreen(viewModel: RecurringViewModel) {
    val report by viewModel.report.collectAsStateWithLifecycle()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Regular payments") },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C5),
        ) {
            Help(
                "Things that happen on a schedule, like rent or salary. Each is added as a planned transaction for the year ahead, " +
                    "so your forecast and budgets know it's coming.",
            )
            ReportOr(report, viewModel::retry) { data -> RecurringBody(viewModel, data) }
        }
    }
}

@Composable
private fun RecurringBody(viewModel: RecurringViewModel, data: RecurringData) {
    var isAdding by rememberSaveable { mutableStateOf<Boolean?>(null) }
    val showForm = isAdding ?: data.views.isEmpty()
    when {
        data.accounts.isEmpty() -> Help("Add an account first, so the payment has somewhere to go.")
        showForm -> SeriesFormView(viewModel, data, canClose = data.views.isNotEmpty(), onDone = { isAdding = false })
        else -> Button(onClick = { isAdding = true }, modifier = Modifier.fillMaxWidth()) { Text("Add a regular payment") }
    }
    if (data.views.isEmpty()) {
        Help("No regular payments yet.")
        return
    }
    Column {
        data.views.forEach { view ->
            SeriesRow(viewModel, view)
            HorizontalDivider(color = MoneytrackTheme.palette.rule)
        }
    }
}

@Composable
private fun SeriesFormView(viewModel: RecurringViewModel, data: RecurringData, canClose: Boolean, onDone: () -> Unit) {
    val form by viewModel.form.collectAsStateWithLifecycle()
    val today = viewModel.today()
    val account = data.accounts.firstOrNull { it.id == form.accountId } ?: data.accounts.first()
    val categories = ordered(data.categories, kindFor(form.direction))
    val byId = data.categories.associateBy { it.id }
    val chosen = byId[form.categoryId]
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
        Choice(listOf(Direction.OUT, Direction.IN), form.direction, label = { if (it == Direction.OUT) "Money out" else "Money in" }, onChoose = viewModel::setDirection)
        OutlinedTextField(
            value = form.amount,
            onValueChange = viewModel::setAmount,
            label = { Text("Amount each time, ${account.currency}") },
            placeholder = { Text("0.00") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
            modifier = Modifier.fillMaxWidth(),
        )
        if (categories.isEmpty()) {
            Help(if (form.direction == Direction.OUT) "No spending categories yet." else "No income categories yet.")
        } else {
            CategoryChips(categories, byId, form.categoryId, onChoose = viewModel::setCategory)
        }
        OutlinedTextField(
            value = form.label,
            onValueChange = viewModel::setLabel,
            label = { Text(if (chosen == null) "Description" else "Description (optional)") },
            placeholder = { Text(chosen?.name ?: if (form.direction == Direction.OUT) "Rent, Spintex" else "Salary") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            modifier = Modifier.fillMaxWidth(),
        )
        if (data.accounts.size > 1) {
            Picker("Account", data.accounts.map { it.id }, account.id, name = { id -> data.accounts.first { it.id == id }.name }, onChoose = viewModel::setAccount, modifier = Modifier.fillMaxWidth())
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
            Picker("Repeats every", INTERVAL_CHOICES, form.interval, name = { it.toString() }, onChoose = viewModel::setInterval, modifier = Modifier.weight(1f))
            Picker("Unit", RecurrenceFreq.entries, form.freq, name = { unitName(it, form.interval) }, onChoose = viewModel::setFreq, modifier = Modifier.weight(1.4f))
        }
                DateField("First date", form.startsOn, words = { LONG_DATE.format(it) }, onDay = viewModel::setStartsOn, earliest = viewModel.earliestStart())
                DateField(
            "Until (optional)",
            form.endsOn,
            words = { LONG_DATE.format(it) },
            onDay = viewModel::setEndsOn,
            onClear = { viewModel.setEndsOn(null) },
            earliest = form.startsOn,
        )
        Text(
            seriesSummary(form.freq, form.interval, form.startsOn, form.endsOn, today) { LONG_DATE.format(it) },
            style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        )
        form.problem?.let { Problem(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
            if (canClose) TextButton(onClick = onDone) { Text("Done") }
            Button(
                onClick = { viewModel.add(data) },
                enabled = !form.isSaving,
                colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.secondary, contentColor = MaterialTheme.colorScheme.onSecondary),
                modifier = Modifier.weight(1f),
            ) { Text(if (form.isSaving) "Adding" else "Add regular payment") }
        }
    }
}

@Composable
private fun SeriesRow(viewModel: RecurringViewModel, view: RecurringViewDto) {
    val palette = MoneytrackTheme.palette
    val stopping by viewModel.stopping.collectAsStateWithLifecycle()
        val stopProblem by viewModel.stopProblem.collectAsStateWithLifecycle()
    val isStopping by viewModel.isStopping.collectAsStateWithLifecycle()
    val rule = view.rule
    val isIncome = rule.direction == Direction.IN
    Column(Modifier.padding(vertical = Spacing.C3), verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
        Row(verticalAlignment = Alignment.Top) {
            Column(Modifier.weight(1f)) {
                Text(rule.label, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
                Text(
                    "${cadence(rule.freq, rule.interval.toInt(), LocalDate.parse(rule.startsOn))} · ${view.accountName}" +
                        rule.counterparty?.let { " · $it" }.orEmpty(),
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.inkSecondary,
                )
                Text(
                    (view.nextOn?.let { "Next: ${LONG_DATE.format(LocalDate.parse(it))}" } ?: "Ended") +
                        rule.endsOn?.let { " · until ${LONG_DATE.format(LocalDate.parse(it))}" }.orEmpty(),
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.inkSecondary,
                )
            }
            Text(signedText(rule.amount, rule.direction), style = MaterialTheme.typography.bodyLarge, color = if (isIncome) palette.income else palette.ink)
        }
        if (stopping == rule.id) {
            Help("Its future planned payments will be removed. Past ones stay.")
            Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
                TextButton(onClick = { viewModel.askToStop(null) }) { Text("Keep it") }
                                OutlinedButton(onClick = viewModel::stop, enabled = !isStopping) {
                    Text(if (isStopping) "Stopping" else "Stop it", color = palette.grade)
                }
            }
            stopProblem?.let { Problem(it) }
        } else {
            Row {
                Spacer(Modifier.weight(1f))
                TextButton(onClick = { viewModel.askToStop(rule.id) }) { Text("Stop…") }
            }
        }
    }
}
