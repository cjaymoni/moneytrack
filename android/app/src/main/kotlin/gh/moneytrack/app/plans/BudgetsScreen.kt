package gh.moneytrack.app.plans

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.insights.Choice
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.ReportOr
import gh.moneytrack.app.insights.SectionHeading
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.CROSS_HATCH_DEGREES
import gh.moneytrack.app.ui.HATCH_DEGREES
import gh.moneytrack.app.ui.Seal
import gh.moneytrack.app.ui.hatch
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.signedFigure
import gh.moneytrack.app.ui.balanceText
import gh.moneytrack.app.ui.fullName
import gh.moneytrack.app.ui.noteButton
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.BudgetLevel
import uniffi.mt_ffi.BudgetStatusDto
import uniffi.mt_ffi.BudgetPeriod
import uniffi.mt_ffi.BudgetViewDto

private val LONG_DATE = DateTimeFormatter.ofPattern("EEEE d MMMM yyyy", Locale.UK)

/** What each period's limit counts from, said under the add form. */
private fun periodHelp(period: BudgetPeriod): String = when (period) {
    BudgetPeriod.WEEKLY -> "Each week starts today."
    BudgetPeriod.MONTHLY -> "Counts from the 1st of this month."
    BudgetPeriod.YEARLY -> "Counts from 1 January."
}

private fun periodName(period: BudgetPeriod): String = when (period) {
    BudgetPeriod.WEEKLY -> "Weekly"
    BudgetPeriod.MONTHLY -> "Monthly"
    BudgetPeriod.YEARLY -> "Yearly"
}

/** Budgets: a spending limit for a category, or for everything. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BudgetsScreen(viewModel: BudgetsViewModel) {
    val report by viewModel.report.collectAsStateWithLifecycle()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Budgets") },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C5),
        ) {
            Help("A spending limit for a category, or for everything. A limit on a category includes the categories inside it.")
            ReportOr(report, viewModel::retry) { data -> BudgetsBody(viewModel, data) }
        }
    }
}

@Composable
private fun BudgetsBody(viewModel: BudgetsViewModel, data: BudgetsData) {
    val today = viewModel.today()
    val running = data.views.filter { it.now != null }
    val earlier = data.views.filter { it.now == null }
    var isAdding by rememberSaveable { mutableStateOf<Boolean?>(null) }
    val showForm = isAdding ?: running.isEmpty()

    if (showForm) {
        AddBudgetForm(viewModel, data, canClose = running.isNotEmpty(), onDone = { isAdding = false })
    } else {
        Button(onClick = { isAdding = true }, colors = noteButton(), modifier = Modifier.fillMaxWidth()) { Text("Add a budget") }
    }

    if (running.isEmpty()) {
        Help("No budgets yet.")
    } else {
        Column {
            running.forEach { view ->
                BudgetRow(viewModel, view, today)
                HorizontalDivider(color = MoneytrackTheme.palette.rule)
            }
        }
    }

    if (earlier.isNotEmpty()) {
        Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
            SectionHeading("Earlier budgets")
            earlier.forEach { view ->
                Text(earlierLine(view) { LONG_DATE.format(it) }, style = MaterialTheme.typography.bodyMedium, color = MoneytrackTheme.palette.ink2)
            }
        }
    }
}

@Composable
private fun AddBudgetForm(viewModel: BudgetsViewModel, data: BudgetsData, canClose: Boolean, onDone: () -> Unit) {
    val form by viewModel.form.collectAsStateWithLifecycle()
    val byId = data.categories.associateBy { it.id }
    val currency = form.currency?.takeIf { it in data.currencies } ?: data.currencies.firstOrNull() ?: "GHS"
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3), modifier = Modifier.semantics { contentDescription = "Set a budget" }) {
        Choice(BudgetPeriod.entries, form.period, label = ::periodName, onChoose = viewModel::setPeriod)
        Picker(
            label = "For",
            options = listOf<String?>(null) + data.categories.map { it.id },
            chosen = form.categoryId,
            name = { id -> id?.let { byId[it]?.let { category -> fullName(category, byId) } } ?: "All spending" },
            onChoose = viewModel::setCategory,
            modifier = Modifier.fillMaxWidth(),
        )
        OutlinedTextField(
            value = form.limit,
            onValueChange = viewModel::setLimit,
            label = { Text(if (data.currencies.size > 1) "Limit" else "Limit, $currency") },
            placeholder = { Text("500") },
            singleLine = true,
            isError = form.problem != null,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
            modifier = Modifier.fillMaxWidth(),
        )
        if (data.currencies.size > 1) {
            Picker("Currency", data.currencies, currency, name = { it }, onChoose = viewModel::setCurrency, modifier = Modifier.fillMaxWidth())
        }
        Picker("Warn me", WARN_CHOICES, form.warnAtBps, name = ::warnLabel, onChoose = viewModel::setWarn, modifier = Modifier.fillMaxWidth())
        Help(periodHelp(form.period))
        form.problem?.let { Problem(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
            if (canClose) TextButton(onClick = onDone) { Text("Done") }
            Button(
                onClick = { viewModel.add(data.currencies) },
                enabled = !form.isSaving,
                colors = noteButton(),
                modifier = Modifier.weight(1f),
            ) { Text(if (form.isSaving) "Setting" else "Set budget") }
        }
    }
}

@Composable
private fun BudgetRow(viewModel: BudgetsViewModel, view: BudgetViewDto, today: LocalDate) {
    val palette = MoneytrackTheme.palette
    val now = view.now ?: return
    val edit by viewModel.edit.collectAsStateWithLifecycle()
    val isEditing = edit?.budgetId == view.budget.id
    val currency = view.budget.cap.currency
    Column(Modifier.padding(vertical = Spacing.C3), verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            TextButton(
                onClick = { viewModel.toggleEditing(view) },
                modifier = Modifier.heightIn(min = Spacing.TARGET).semantics { contentDescription = "${view.name}, edit" },
            ) { Text(view.name, style = MaterialTheme.typography.titleSmall, color = palette.ink) }
            Spacer(Modifier.weight(1f))
        }
        // What is left leads, in Bodoni; past the limit it is the overspend, in vermilion.
        val isOver = now.level == BudgetLevel.OVER
        Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(Spacing.C2)) {
            Text(
                signedFigure(balanceText(now.remaining)),
                style = MaterialTheme.typography.headlineSmall,
                color = if (isOver) palette.vermilion else palette.ink,
                modifier = Modifier.alignByBaseline(),
            )
            Text(
                "${if (isOver) "over" else "left"} of ${balanceText(now.cap)} $currency · ${balanceText(now.spent)} spent",
                style = MaterialTheme.typography.bodySmall,
                color = palette.ink3,
                modifier = Modifier.alignByBaseline(),
            )
        }
        MeterBar(now, today)
        val foot = budgetFoot(now, today)
        val footColour = if (foot.isOver) palette.vermilion else palette.ink2
        Row {
            Text(foot.left, style = MaterialTheme.typography.labelSmall, color = footColour, modifier = Modifier.weight(1f))
            Text(foot.right, style = MaterialTheme.typography.labelSmall, color = footColour)
        }
        plannedLine(view)?.let { line ->
            val isOverLater = view.expected?.level == BudgetLevel.OVER
            Text(line, style = MaterialTheme.typography.bodySmall, color = if (isOverLater) palette.vermilion else palette.ink2)
        }
        if (isEditing) edit?.let { ChangeForm(viewModel, it, view.name) }
    }
}

/**
 * The engraved meter: a recessed track with ink hatching up to what is spent, a seal pin at the
 * limit four fifths along, vermilion cross-hatch past it, and a plum tick where an even pace
 * would be today. Silent to a screen reader: the line under it says the same in words.
 */
@Composable
private fun MeterBar(now: BudgetStatusDto, today: LocalDate) {
    val palette = MoneytrackTheme.palette
    val shown = meter(now.usedBps.toInt())
    val pace = paceAt(now.periodStartsOn, now.periodEndsOn, today)
    val isOver = now.level == BudgetLevel.OVER
    BoxWithConstraints(Modifier.fillMaxWidth().height(PIN_SIZE).clearAndSetSemantics {}) {
        Canvas(Modifier.fillMaxSize()) {
            val track = TRACK_HEIGHT.toPx()
            val top = (size.height - track) / 2
            val radius = CornerRadius(track / 2)
            drawRoundRect(palette.sunk, Offset(0f, top), Size(size.width, track), radius)
            clipRect(top = top, bottom = top + track) {
                hatch(palette.ink, 0f, size.width * shown.spent, HATCH_DEGREES)
                if (shown.past > 0f) {
                    val from = size.width * CAP_AT
                    val to = from + size.width * shown.past
                    hatch(palette.vermilion, from, to, HATCH_DEGREES)
                    hatch(palette.vermilion, from, to, CROSS_HATCH_DEGREES)
                }
            }
            val tick = size.width * pace
            drawLine(palette.plum, Offset(tick, top - 3.dp.toPx()), Offset(tick, top + track + 3.dp.toPx()), strokeWidth = 2.dp.toPx())
        }
        Seal(
            PIN_SIZE,
            if (isOver) palette.vermilion else palette.ink,
            Modifier.offset(x = maxWidth * CAP_AT - PIN_SIZE / 2),
            isPin = true,
        )
    }
}

private val TRACK_HEIGHT = 12.dp
private val PIN_SIZE = 20.dp

@Composable
private fun ChangeForm(viewModel: BudgetsViewModel, edit: BudgetEdit, name: String) {
    Column(
        Modifier.padding(top = Spacing.C2).semantics { contentDescription = "Change the limit for $name" },
        verticalArrangement = Arrangement.spacedBy(Spacing.C3),
    ) {
        OutlinedTextField(
            value = edit.limit,
            onValueChange = viewModel::setEditLimit,
            label = { Text("Limit, ${edit.currency}") },
            supportingText = { Text("Applies from this period on. Earlier periods keep their old limit.") },
            singleLine = true,
            isError = edit.problem != null,
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
            modifier = Modifier.fillMaxWidth(),
        )
        // A warning set elsewhere that is not one of the choices still shows, as itself.
        val choices = (WARN_CHOICES + edit.warnAtBps).distinct().sorted()
        Picker("Warn me", choices, edit.warnAtBps, name = ::warnLabel, onChoose = viewModel::setEditWarn, modifier = Modifier.fillMaxWidth())
        edit.problem?.let { Problem(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP), verticalAlignment = Alignment.CenterVertically) {
            OutlinedButton(onClick = viewModel::remove, enabled = !edit.isSaving) {
                Text("Remove budget", color = MoneytrackTheme.palette.vermilion)
            }
            Spacer(Modifier.weight(1f))
            TextButton(onClick = viewModel::cancelEditing) { Text("Cancel") }
            Button(
                onClick = viewModel::saveEdit,
                enabled = !edit.isSaving,
                colors = noteButton(),
            ) { Text(if (edit.isSaving) "Saving" else "Save") }
        }
    }
}

/** A form's refusal, said aloud as it appears. */
@Composable
internal fun Problem(text: String) {
    Text(
        text,
        color = MaterialTheme.colorScheme.error,
        style = MaterialTheme.typography.bodyMedium,
        modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
    )
}
