package gh.moneytrack.app.imports

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.insights.Report
import gh.moneytrack.app.insights.failedReport
import gh.moneytrack.app.ui.LiveRead
import gh.moneytrack.app.ui.NO_FILE_PICKER
import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.core.Ledger
import java.io.IOException
import java.io.InputStream
import java.io.ByteArrayOutputStream
import java.time.LocalDate
import java.time.ZoneId
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.ChangedTable
import uniffi.mt_ffi.CsvAmountColumns
import uniffi.mt_ffi.CsvDateFormat
import uniffi.mt_ffi.CsvDelimiter
import uniffi.mt_ffi.CsvMappingDto
import uniffi.mt_ffi.CsvPreviewDto
import uniffi.mt_ffi.csvDatesFit
import uniffi.mt_ffi.ImportedDto
import uniffi.mt_ffi.StatementFormat
import uniffi.mt_ffi.StoreException

private const val BYTES_PER_MB = 1024 * 1024

/** The largest file Rust will read; a bigger one is refused before it is read into memory. */
const val MOST_STATEMENT_BYTES = 5 * BYTES_PER_MB

/** How many of a file's first bytes are searched for an OFX header. */
private const val OFX_SNIFF_BYTES = 1024

/** How many lines the "how it reads" check shows. */
const val SAMPLE_LINES = 3

/** A statement file as picked, read whole. */
class StatementFile(val name: String?, val bytes: ByteArray)

/**
 * A file the person picked, not yet read. [read] returns it whole, or null when it is larger
 * than [MOST_STATEMENT_BYTES]; it may throw [IOException]. It runs off the main thread.
 */
fun interface PickedFile {
    suspend fun read(): StatementFile?
}

/**
 * Reads [input] whole unless it holds more than [limit] bytes, in which case it stops one
 * byte past the limit and returns null, so a huge file never lands in memory.
 */
fun readCapped(input: InputStream, limit: Int = MOST_STATEMENT_BYTES): ByteArray? {
    val out = ByteArrayOutputStream()
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    while (true) {
        val count = input.read(buffer)
        if (count < 0) return out.toByteArray()
        out.write(buffer, 0, count)
        if (out.size() > limit) return null
    }
}

/**
 * Which kind of statement a file is: OFX by its extension (.ofx, .qfx) or by the header at
 * its start, which banks write even when the name says nothing; otherwise CSV.
 */
fun formatOf(file: StatementFile): StatementFormat {
    val name = file.name.orEmpty().lowercase(Locale.ROOT)
    if (name.endsWith(".ofx") || name.endsWith(".qfx")) return StatementFormat.OFX
    val start = String(file.bytes, 0, minOf(file.bytes.size, OFX_SNIFF_BYTES), Charsets.ISO_8859_1).uppercase(Locale.ROOT)
    return if ("OFXHEADER" in start || "<OFX>" in start) StatementFormat.OFX else StatementFormat.CSV
}

/**
 * Which column holds what, as the person is choosing it. Columns count from 0; null is "not
 * chosen". The money is in one signed column, or in two when [isSplit].
 */
data class MappingForm(
    val skipRows: Int = 0,
    val hasHeader: Boolean = true,
    val date: Int? = null,
    val dateFormat: CsvDateFormat = CsvDateFormat.DAY_MONTH_YEAR,
    val isSplit: Boolean = false,
    val amount: Int? = null,
    val moneyIn: Int? = null,
    val moneyOut: Int? = null,
    val label: Int? = null,
    val counterparty: Int? = null,
    val reference: Int? = null,
    val balance: Int? = null,
)

/** A form checked: the mapping to import with, or what is still missing. */
sealed interface CheckedForm {
    data class Ready(val mapping: CsvMappingDto) : CheckedForm

    data class Incomplete(val reason: String) : CheckedForm
}

/**
 * Checks a form and, if it is complete, turns it into the mapping Rust reads.
 *
 * The date, the amount and the description must each be their own column: a statement that
 * really shared one would not read anyway, and the likelier story is a slip of the finger.
 * The optional columns may not reuse the date or an amount column, for the same reason.
 */
fun checkForm(form: MappingForm, delimiter: CsvDelimiter): CheckedForm {
    val date = form.date ?: return CheckedForm.Incomplete("Choose the column with the date.")
    val label = form.label ?: return CheckedForm.Incomplete("Choose the column with the description.")
    val amount: CsvAmountColumns
    val amountColumns: List<Int>
    if (form.isSplit) {
        val moneyIn = form.moneyIn ?: return CheckedForm.Incomplete("Choose the column for money in.")
        val moneyOut = form.moneyOut ?: return CheckedForm.Incomplete("Choose the column for money out.")
        amount = CsvAmountColumns.Split(moneyIn.toUShort(), moneyOut.toUShort())
        amountColumns = listOf(moneyIn, moneyOut)
    } else {
        val column = form.amount ?: return CheckedForm.Incomplete("Choose the column with the amount.")
        amount = CsvAmountColumns.Signed(column.toUShort())
        amountColumns = listOf(column)
    }
    val required = listOf(date, label) + amountColumns
    if (required.toSet().size != required.size) {
        return CheckedForm.Incomplete("The date, the description and the amount each need their own column.")
    }
    val optional = listOfNotNull(form.counterparty, form.reference, form.balance)
    if (optional.any { it == date || it in amountColumns }) {
        return CheckedForm.Incomplete("The payee, reference and balance can't share the date or amount column.")
    }
    return CheckedForm.Ready(
        CsvMappingDto(
            delimiter = delimiter,
            skipRows = form.skipRows.toUShort(),
            hasHeader = form.hasHeader,
            date = date.toUShort(),
            dateFormat = form.dateFormat,
            amount = amount,
            label = label.toUShort(),
            counterparty = form.counterparty?.toUShort(),
            reference = form.reference?.toUShort(),
            balance = form.balance?.toUShort(),
        ),
    )
}

/** Where a CSV import starts: the rows it shows, the delimiter they were split on, and the column form. */
data class CsvStart(val delimiter: CsvDelimiter, val rows: List<List<String>>, val form: MappingForm)

/**
 * Starts from the account's saved mapping when its dates read in this file, split on its own
 * delimiter; otherwise from the file as sniffed, with the columns guessed afresh. A mapping
 * whose dates don't read was made for some other layout and would have every line refused,
 * and its delimiter is as suspect as its columns.
 *
 * @param sniffed the file split on the delimiter the core guessed, carrying the saved mapping.
 * @param asSaved the file split on the saved mapping's delimiter when that differs from the
 *   guessed one; null when it is the same, or there is no saved mapping.
 */
fun csvStart(sniffed: CsvPreviewDto, asSaved: CsvPreviewDto?): CsvStart {
    val saved = sniffed.savedMapping
    if (saved != null) {
        val rows = asSaved?.rows ?: sniffed.rows
        if (csvDatesFit(rows, saved)) return CsvStart(asSaved?.delimiter ?: sniffed.delimiter, rows, formOf(saved))
    }
    return CsvStart(sniffed.delimiter, sniffed.rows, guessForm(sniffed.rows))
}

/** A saved mapping as a form to start from. */
fun formOf(mapping: CsvMappingDto): MappingForm {
    val amount = mapping.amount
    return MappingForm(
        skipRows = mapping.skipRows.toInt(),
        hasHeader = mapping.hasHeader,
        date = mapping.date.toInt(),
        dateFormat = mapping.dateFormat,
        isSplit = amount is CsvAmountColumns.Split,
        amount = (amount as? CsvAmountColumns.Signed)?.column?.toInt(),
        moneyIn = (amount as? CsvAmountColumns.Split)?.moneyIn?.toInt(),
        moneyOut = (amount as? CsvAmountColumns.Split)?.moneyOut?.toInt(),
        label = mapping.label.toInt(),
        counterparty = mapping.counterparty?.toInt(),
        reference = mapping.reference?.toInt(),
        balance = mapping.balance?.toInt(),
    )
}

/** Header words that name each column, as banks in Ghana and elsewhere print them. */
private val DATE_WORDS = listOf("date")
private val LABEL_WORDS = listOf("description", "narration", "details", "particulars", "memo", "remarks", "narrative")
private val AMOUNT_WORDS = listOf("amount")
private val MONEY_OUT_WORDS = listOf("debit", "withdrawal", "paid out", "money out")
private val MONEY_IN_WORDS = listOf("credit", "deposit", "paid in", "money in")
private val BALANCE_WORDS = listOf("balance")
private val REFERENCE_WORDS = listOf("reference", "ref")
private val COUNTERPARTY_WORDS = listOf("payee", "beneficiary", "counterparty")

/**
 * A first guess at the form from a preview: columns found by their header words, and the
 * order of the date read off the first rows. Only a guess — the person sees how the first
 * lines read before importing — and a file without recognisable headers leaves every column
 * to be chosen.
 */
fun guessForm(rows: List<List<String>>): MappingForm {
    // The header is the first row naming both a date and a money column. Banks often print
    // the account and the period above it, and "Statement date: 01/11/2026" names a date
    // without being the header.
    fun names(cells: List<List<String>>, terms: List<String>, except: Set<Int> = emptySet()): Int? =
        cells.indices.firstOrNull { index -> index !in except && terms.any { term -> term.split(' ').all { it in cells[index] } } }
    // In different columns: a line split on the wrong delimiter is one cell holding every word.
    val headerAt = rows.indexOfFirst { row ->
        val cells = row.map(::words)
        val date = names(cells, DATE_WORDS)
        date != null && names(cells, AMOUNT_WORDS + MONEY_IN_WORDS + MONEY_OUT_WORDS, except = setOf(date)) != null
    }
    if (headerAt < 0) return MappingForm(hasHeader = false)
    val header = rows[headerAt].map(::words)
    fun find(terms: List<String>, except: Set<Int>): Int? = names(header, terms, except)

    val date = find(DATE_WORDS, emptySet())
    val taken = setOfNotNull(date)
    // Two money columns before one: "Debit Amount" and "Credit Amount" both say amount.
    val moneyOut = find(MONEY_OUT_WORDS, taken)
    val moneyIn = find(MONEY_IN_WORDS, taken + setOfNotNull(moneyOut))
    val isSplit = moneyIn != null && moneyOut != null
    val amount = if (isSplit) null else find(AMOUNT_WORDS, taken)
    val amountColumns = if (isSplit) setOfNotNull(moneyIn, moneyOut) else setOfNotNull(amount)
    val label = find(LABEL_WORDS, taken + amountColumns)
    val used = taken + amountColumns + setOfNotNull(label)
    val balance = find(BALANCE_WORDS, used)
    val reference = find(REFERENCE_WORDS, used + setOfNotNull(balance))
    val counterparty = find(COUNTERPARTY_WORDS, used + setOfNotNull(balance, reference))
    val dates = date?.let { column -> rows.drop(headerAt + 1).mapNotNull { it.getOrNull(column) } }.orEmpty()
    return MappingForm(
        skipRows = headerAt,
        hasHeader = true,
        date = date,
        dateFormat = guessDateFormat(dates),
        isSplit = isSplit,
        amount = amount,
        moneyIn = if (isSplit) moneyIn else null,
        moneyOut = if (isSplit) moneyOut else null,
        label = label,
        counterparty = counterparty,
        reference = reference,
        balance = balance,
    )
}

/** A header cell as lower-case words: "Value Date (GMT)" is value, date, gmt. */
private fun words(cell: String): List<String> =
    cell.lowercase(Locale.ROOT).split(Regex("[^\\p{L}\\p{N}]+")).filter(String::isNotEmpty)

/**
 * The order of day, month and year in [samples]: year first when a sample starts with four
 * digits, month first when a month name or a number over 12 says so, and day first otherwise
 * — which is how dates are written in Ghana.
 */
fun guessDateFormat(samples: List<String>): CsvDateFormat {
    val parts = samples.map { sample -> sample.trim().split('/', '-', '.', ' ', ',').filter(String::isNotEmpty) }.filter { it.size >= 3 }
    if (parts.isEmpty()) return CsvDateFormat.DAY_MONTH_YEAR
    if (parts.all { it[0].length == 4 && it[0].all(Char::isDigit) }) return CsvDateFormat.YEAR_MONTH_DAY
    val isMonthFirst = parts.any { it[0].first().isLetter() || (it[1].toIntOrNull() ?: 0) > MONTHS_IN_YEAR }
    val isDayFirst = parts.any { it[1].first().isLetter() || (it[0].toIntOrNull() ?: 0) > MONTHS_IN_YEAR }
    return if (isMonthFirst && !isDayFirst) CsvDateFormat.MONTH_DAY_YEAR else CsvDateFormat.DAY_MONTH_YEAR
}

private const val MONTHS_IN_YEAR = 12

/** What each column is called: its header when the file has one, otherwise "Column N". */
fun columnNames(rows: List<List<String>>, form: MappingForm): List<String> {
    val width = rows.maxOfOrNull { it.size } ?: 0
    val header = if (form.hasHeader) rows.getOrNull(form.skipRows).orEmpty() else emptyList()
    return (0 until width).map { index ->
        header.getOrNull(index)?.trim()?.takeIf(String::isNotEmpty) ?: "Column ${index + 1}"
    }
}

/** One line as the current form reads it, for checking before importing. */
data class SampleLine(val date: String, val label: String, val amount: String)

/**
 * The first lines as the form would read them, cell for cell. Not a parse — Rust does that —
 * but enough to see that the date is in the date column and the money in the money column.
 */
fun sampleLines(rows: List<List<String>>, form: MappingForm, count: Int = SAMPLE_LINES): List<SampleLine> {
    val first = form.skipRows + if (form.hasHeader) 1 else 0
    fun cell(row: List<String>, column: Int?) = column?.let(row::getOrNull)?.trim().orEmpty()
    return rows.drop(first).filter { row -> row.any(String::isNotBlank) }.take(count).map { row ->
        val amount = if (form.isSplit) {
            val moneyIn = cell(row, form.moneyIn)
            val moneyOut = cell(row, form.moneyOut)
            when {
                moneyOut.isNotEmpty() && moneyIn.isEmpty() -> "out $moneyOut"
                moneyIn.isNotEmpty() && moneyOut.isEmpty() -> "in $moneyIn"
                else -> listOf(moneyIn, moneyOut).filter(String::isNotEmpty).joinToString(" / ")
            }
        } else {
            cell(row, form.amount)
        }
        SampleLine(cell(row, form.date), cell(row, form.label), amount)
    }
}

/** What an import did, in a sentence. */
fun importSummary(imported: ImportedDto): String {
    val read = imported.read.toInt()
    val added = imported.added.toInt()
    val seen = imported.alreadySeen.toInt()
    if (read == 0) return "No lines could be read from this file."
    val lines = if (read == 1) "1 line" else "$read lines"
    val parts = buildList {
        add(if (added == 1) "1 is new" else "$added are new")
        if (seen > 0) add("$seen ${if (seen == 1) "was" else "were"} already imported")
    }
    return "Read $lines: ${parts.joinToString(", ")}."
}

/** The lines left out, one per entry, and how many more there were than are listed. */
fun problemLines(imported: ImportedDto): List<String> {
    val listed = imported.problems.map { "Line ${it.lineNo}: ${it.reason.replaceFirstChar(Char::uppercaseChar)}" }
    val more = imported.problemCount.toInt() - listed.size
    return if (more > 0) listed + "and $more more" else listed
}

/** Where an import is up to. */
sealed interface ImportStage {
    /** No file yet. */
    data object Empty : ImportStage

    /** A CSV file picked, and the columns being chosen. */
    data class Csv(val file: StatementFile, val delimiter: CsvDelimiter, val rows: List<List<String>>, val form: MappingForm) : ImportStage

    /** An OFX file picked: nothing to choose. */
    data class Ofx(val file: StatementFile) : ImportStage

    /** Imported. */
    data class Done(val fileName: String?, val imported: ImportedDto) : ImportStage
}

/** Choosing an account and a statement file, and reading it into the inbox. */
class ImportViewModel(
    private val ledger: Ledger,
    initialAccountId: String? = null,
    reading: CoroutineDispatcher = Dispatchers.Default,
    private val files: CoroutineDispatcher = Dispatchers.IO,
    private val today: () -> LocalDate = LocalDate::now,
    private val zone: () -> ZoneId = ZoneId::systemDefault,
) : ViewModel() {
    private val live = LiveRead(
        viewModelScope, ledger, setOf(ChangedTable.ACCOUNTS), flowOf(Unit), Report.Loading, reading,
        read = { Report.Ready(ledger.accounts().filter { it.archivedAt == null }) },
        unreadable = failedReport<Unit>("the accounts to import into"),
    )

    /** The accounts a statement can go into: every one not archived. */
    val accounts: StateFlow<Report<List<AccountDto>>> = live.state

    private val mutableAccountId = MutableStateFlow(initialAccountId)
    val accountId: StateFlow<String?> = mutableAccountId.asStateFlow()

    private val mutableStage = MutableStateFlow<ImportStage>(ImportStage.Empty)
    val stage: StateFlow<ImportStage> = mutableStage.asStateFlow()

    private val mutableProblem = MutableStateFlow<String?>(null)
    val problem: StateFlow<String?> = mutableProblem.asStateFlow()

    private val mutableIsBusy = MutableStateFlow(false)

    /** A file is being read or imported; another action waits rather than racing it. */
    val isBusy: StateFlow<Boolean> = mutableIsBusy.asStateFlow()

    /**
     * The account the statement is for. A file already picked stays picked: its columns
     * do not depend on the account.
     */
    fun chooseAccount(accountId: String) {
        mutableAccountId.value = accountId
    }

    /**
     * Reads a picked file and gets it ready: an OFX file is ready as it is; a CSV file is
     * split for choosing columns, starting from the account's saved mapping or a guess.
     */
    fun pick(picked: PickedFile) {
        val account = mutableAccountId.value
        if (account == null) {
            mutableProblem.value = "Choose the account this statement is for first."
            return
        }
        busy("read a statement file", "That file could not be read. Try again.") {
            val file = try {
                withContext(files) { picked.read() }
            } catch (unopened: IOException) {
                mutableProblem.value = refusalOr(unopened, "That file could not be opened.", "open a statement file")
                return@busy
            }
            if (file == null) {
                mutableProblem.value = "That file is larger than ${MOST_STATEMENT_BYTES / BYTES_PER_MB} MB. Export a shorter stretch of dates and import each part."
                return@busy
            }
            mutableStage.value = when (formatOf(file)) {
                StatementFormat.OFX -> ImportStage.Ofx(file)
                StatementFormat.CSV -> csvStage(account, file)
            }
        }
    }

    /** Splits the file again on another delimiter; the columns are guessed afresh. */
    fun changeDelimiter(delimiter: CsvDelimiter) {
        val csv = mutableStage.value as? ImportStage.Csv ?: return
        val account = mutableAccountId.value ?: return
        busy("split a statement file again", "That file could not be read. Try again.") {
            val preview = ledger.previewCsv(account, csv.file.bytes, delimiter)
            mutableStage.value = csv.copy(delimiter = preview.delimiter, rows = preview.rows, form = guessForm(preview.rows))
        }
    }

    /** Replaces the column choices. */
    fun edit(change: (MappingForm) -> MappingForm) {
        mutableStage.update { stage -> if (stage is ImportStage.Csv) stage.copy(form = change(stage.form)) else stage }
    }

    /** Reads the statement into the inbox. */
    fun import() {
        val account = mutableAccountId.value ?: return
        val (file, format, mapping) = when (val stage = mutableStage.value) {
            is ImportStage.Ofx -> Triple(stage.file, StatementFormat.OFX, null)
            is ImportStage.Csv -> when (val checked = checkForm(stage.form, stage.delimiter)) {
                is CheckedForm.Ready -> Triple(stage.file, StatementFormat.CSV, checked.mapping)
                is CheckedForm.Incomplete -> {
                    mutableProblem.value = checked.reason
                    return
                }
            }
            else -> return
        }
        busy("import a statement", "The statement was not imported. Nothing has changed; try again.") {
            val imported = ledger.importStatement(account, file.name, format, file.bytes, mapping, today(), zone())
            mutableStage.value = ImportStage.Done(file.name, imported)
        }
    }

    /** The open dialog could not be shown: say so, and keep what was already picked. */
    fun noFilePicker() {
        mutableProblem.value = NO_FILE_PICKER
    }

    /** Puts the file down, for picking another. */
    fun startOver() {
        if (mutableIsBusy.value) return
        mutableProblem.value = null
        mutableStage.value = ImportStage.Empty
    }

    fun retry() = live.retry()

    private suspend fun csvStage(account: String, file: StatementFile): ImportStage.Csv {
        val sniffed = ledger.previewCsv(account, file.bytes)
        val saved = sniffed.savedMapping
        // The account's own delimiter is tried before the guess, which is only a count of
        // which separator appears most.
        val asSaved = if (saved != null && saved.delimiter != sniffed.delimiter) ledger.previewCsv(account, file.bytes, saved.delimiter) else null
        val start = csvStart(sniffed, asSaved)
        return ImportStage.Csv(file, start.delimiter, start.rows, start.form)
    }

    /** Runs one action, holding every other until it ends. */
    private fun busy(operation: String, sentence: String, work: suspend () -> Unit) {
        if (mutableIsBusy.value) return
        mutableIsBusy.value = true
        mutableProblem.value = null
        viewModelScope.launch {
            try {
                work()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (gone: StoreException.NotFound) {
                mutableProblem.value = refusalOr(gone, "That account is no longer there. Choose another.", operation)
            } catch (failure: Exception) {
                mutableProblem.value = refusalOr(failure, sentence, operation)
            } finally {
                mutableIsBusy.value = false
            }
        }
    }
}
