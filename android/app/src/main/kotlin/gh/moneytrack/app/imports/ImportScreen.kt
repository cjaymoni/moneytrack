package gh.moneytrack.app.imports

import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.insights.Choice
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.ReportOr
import gh.moneytrack.app.insights.SectionHeading
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.noteButton
import gh.moneytrack.app.ui.launchOr
import java.io.IOException
import uniffi.mt_ffi.CsvDateFormat
import uniffi.mt_ffi.CsvDelimiter

/** The most lines that can sit above a header; Rust refuses more. */
private const val MOST_SKIPPED = 50

/** Every file type: some providers label an OFX or CSV file oddly, and the content decides. */
private val ANY_FILE = arrayOf("*/*")

/** Import a statement: choose the account, pick the file, say which column is which. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ImportScreen(viewModel: ImportViewModel, onBack: () -> Unit, onReview: () -> Unit) {
    val stage by viewModel.stage.collectAsStateWithLifecycle()
    val problem by viewModel.problem.collectAsStateWithLifecycle()
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    val resolver = LocalContext.current.contentResolver
    val chooser = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let { viewModel.pick(pickedFrom(resolver, it)) }
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Import a statement") },
                navigationIcon = {
                    IconButton(onClick = onBack) { Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Back") }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C5),
        ) {
            when (val current = stage) {
                is ImportStage.Done -> Finished(current, onAnother = viewModel::startOver, onDone = onBack, onReview = onReview)
                else -> {
                    Help("Bring in a CSV or OFX file exported from your bank or mobile money. New lines wait for you to check them; nothing goes into the ledger until you accept it.")
                    AccountChoice(viewModel)
                    FileChoice(current, isBusy, onChoose = { chooser.launchOr(ANY_FILE, viewModel::noFilePicker) }, onPutDown = viewModel::startOver)
                    if (current is ImportStage.Csv) Columns(current, isBusy, viewModel)
                    problem?.let { Problem(it) }
                    if (current is ImportStage.Csv || current is ImportStage.Ofx) {
                        Button(onClick = viewModel::import, enabled = !isBusy, colors = noteButton(), modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.TARGET)) {
                            Text(if (isBusy) "Importing…" else "Import")
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AccountChoice(viewModel: ImportViewModel) {
    val accounts by viewModel.accounts.collectAsStateWithLifecycle()
    val chosen by viewModel.accountId.collectAsStateWithLifecycle()
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        SectionHeading("Account")
        ReportOr(accounts, viewModel::retry) { list ->
            if (list.isEmpty()) {
                Help("Open an account first; a statement is always for one account.")
                return@ReportOr
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                list.forEach { account ->
                    FilterChip(
                        selected = account.id == chosen,
                        onClick = { viewModel.chooseAccount(account.id) },
                        label = { Text("${account.name} · ${account.currency}") },
                    )
                }
            }
        }
    }
}

@Composable
private fun FileChoice(stage: ImportStage, isBusy: Boolean, onChoose: () -> Unit, onPutDown: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        SectionHeading("File")
        val file = (stage as? ImportStage.Csv)?.file ?: (stage as? ImportStage.Ofx)?.file
        if (file == null) {
            OutlinedButton(onClick = onChoose, enabled = !isBusy) { Text(if (isBusy) "Reading…" else "Choose a file") }
            return@Column
        }
        Text(file.name ?: "Unnamed file", style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
        Help(if (stage is ImportStage.Ofx) "An OFX file: its columns are known, so there is nothing to choose." else "A CSV file: say which column holds what.")
        TextButton(onClick = onPutDown, enabled = !isBusy) { Text("Choose a different file") }
    }
}

@Composable
private fun Columns(stage: ImportStage.Csv, isBusy: Boolean, viewModel: ImportViewModel) {
    val form = stage.form
    val names = columnNames(stage.rows, form)
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
        SectionHeading("Columns")
        Text("Separated by", style = MaterialTheme.typography.labelLarge)
        Choice(CsvDelimiter.entries, stage.delimiter, ::delimiterName, onChoose = { if (!isBusy) viewModel.changeDelimiter(it) })
        Ticked("The first line names the columns", form.hasHeader) { checked -> viewModel.edit { it.copy(hasHeader = checked) } }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Lines to skip at the top: ${form.skipRows}", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
            TextButton(onClick = { viewModel.edit { it.copy(skipRows = (it.skipRows - 1).coerceAtLeast(0)) } }, enabled = form.skipRows > 0) { Text("Fewer") }
            TextButton(onClick = { viewModel.edit { it.copy(skipRows = (it.skipRows + 1).coerceAtMost(MOST_SKIPPED)) } }, enabled = form.skipRows < MOST_SKIPPED) { Text("More") }
        }
        ColumnPicker("Date", names, form.date, isOptional = false) { column -> viewModel.edit { it.copy(date = column) } }
        Choice(DATE_ORDERS, form.dateFormat, ::dateOrderName, onChoose = { order -> viewModel.edit { it.copy(dateFormat = order) } })
        ColumnPicker("Description", names, form.label, isOptional = false) { column -> viewModel.edit { it.copy(label = column) } }
        Choice(listOf(false, true), form.isSplit, { if (it) "Money in and out" else "One amount column" }, onChoose = { split -> viewModel.edit { it.copy(isSplit = split) } })
        if (form.isSplit) {
            ColumnPicker("Money in", names, form.moneyIn, isOptional = false) { column -> viewModel.edit { it.copy(moneyIn = column) } }
            ColumnPicker("Money out", names, form.moneyOut, isOptional = false) { column -> viewModel.edit { it.copy(moneyOut = column) } }
        } else {
            ColumnPicker("Amount (minus for money out)", names, form.amount, isOptional = false) { column -> viewModel.edit { it.copy(amount = column) } }
        }
        ColumnPicker("Who it was with", names, form.counterparty, isOptional = true) { column -> viewModel.edit { it.copy(counterparty = column) } }
        ColumnPicker("Bank reference", names, form.reference, isOptional = true) { column -> viewModel.edit { it.copy(reference = column) } }
        ColumnPicker("Balance", names, form.balance, isOptional = true) { column -> viewModel.edit { it.copy(balance = column) } }
        Samples(stage)
    }
}

/** The first lines as the columns chosen would read them. */
@Composable
private fun Samples(stage: ImportStage.Csv) {
    val samples = sampleLines(stage.rows, stage.form)
    val palette = MoneytrackTheme.palette
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
        Text("How the first lines read", style = MaterialTheme.typography.labelLarge)
        if (samples.isEmpty()) {
            Help("No lines below the header. Check the lines to skip.")
            return@Column
        }
        samples.forEach { line ->
            Row {
                Text(line.date.ifEmpty { "no date" }, style = MaterialTheme.typography.bodySmall, color = palette.ink2, modifier = Modifier.weight(1f))
                Text(line.label.ifEmpty { "no description" }, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(2f))
                Text(line.amount.ifEmpty { "no amount" }, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
            }
        }
    }
    (checkForm(stage.form, stage.delimiter) as? CheckedForm.Incomplete)?.let { Help(it.reason) }
}

@Composable
private fun ColumnPicker(label: String, names: List<String>, chosen: Int?, isOptional: Boolean, onChoose: (Int?) -> Unit) {
    var isOpen by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
        Text(label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Box {
            OutlinedButton(onClick = { isOpen = true }) {
                Text(chosen?.let(names::getOrNull) ?: if (isOptional) "None" else "Choose", maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            DropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }) {
                if (isOptional) DropdownMenuItem(text = { Text("None") }, onClick = { isOpen = false; onChoose(null) })
                names.forEachIndexed { index, name ->
                    DropdownMenuItem(text = { Text(name) }, onClick = { isOpen = false; onChoose(index) })
                }
            }
        }
    }
}

@Composable
private fun Ticked(text: String, isTicked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.TARGET).toggleable(value = isTicked, role = Role.Checkbox, onValueChange = onChange),
    ) {
        Checkbox(checked = isTicked, onCheckedChange = null)
        Text(text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(start = Spacing.C2))
    }
}

@Composable
private fun Finished(done: ImportStage.Done, onAnother: () -> Unit, onDone: () -> Unit, onReview: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
        SectionHeading(done.fileName ?: "Imported")
        Text(importSummary(done.imported), style = MaterialTheme.typography.bodyLarge)
        if (done.imported.added > 0u) Help("The new lines are waiting for you to check them before they go into the ledger.")
        val problems = problemLines(done.imported)
        if (problems.isNotEmpty()) {
            Text("Left out", style = MaterialTheme.typography.labelLarge)
            problems.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = MoneytrackTheme.palette.ink2) }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.C2)) {
            OutlinedButton(onClick = onAnother) { Text("Import another") }
            if (done.imported.added > 0u) Button(onClick = onReview, colors = noteButton()) { Text("Check the new lines") } else Button(onClick = onDone, colors = noteButton()) { Text("Done") }
        }
    }
}

private val DATE_ORDERS = listOf(CsvDateFormat.DAY_MONTH_YEAR, CsvDateFormat.MONTH_DAY_YEAR, CsvDateFormat.YEAR_MONTH_DAY)

private fun dateOrderName(order: CsvDateFormat): String = when (order) {
    CsvDateFormat.DAY_MONTH_YEAR -> "Day first"
    CsvDateFormat.MONTH_DAY_YEAR -> "Month first"
    CsvDateFormat.YEAR_MONTH_DAY -> "Year first"
}

private fun delimiterName(delimiter: CsvDelimiter): String = when (delimiter) {
    CsvDelimiter.COMMA -> "Comma"
    CsvDelimiter.SEMICOLON -> "Semicolon"
    CsvDelimiter.TAB -> "Tab"
    CsvDelimiter.PIPE -> "Bar"
}

/** A picked document, read through the platform's resolver when the view model asks. */
private fun pickedFrom(resolver: ContentResolver, uri: Uri) = PickedFile {
    val stream = resolver.openInputStream(uri) ?: throw IOException("the provider gave no stream for the picked file")
    stream.use(::readCapped)?.let { bytes -> StatementFile(displayName(resolver, uri), bytes) }
}

/** The file's name as the provider shows it, or null when it gives none. */
private fun displayName(resolver: ContentResolver, uri: Uri): String? =
    resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0) else null
    }
