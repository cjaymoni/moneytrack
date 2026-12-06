package gh.moneytrack.app.imports

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.ui.NO_FILE_PICKER
import java.io.ByteArrayInputStream
import java.io.IOException
import java.time.LocalDate
import java.time.ZoneOffset
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.CsvAmountColumns
import uniffi.mt_ffi.CsvDateFormat
import uniffi.mt_ffi.CsvDelimiter
import uniffi.mt_ffi.CsvMappingDto
import uniffi.mt_ffi.CsvPreviewDto
import uniffi.mt_ffi.ImportedDto
import uniffi.mt_ffi.LineProblemDto
import uniffi.mt_ffi.StatementFormat

class ImportingTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val testLedger = TestLedger()
    private val viewModels = TestViewModels()

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        testLedger.delete()
    }

    private suspend fun <T> StateFlow<T>.reaches(test: (T) -> Boolean): T = withTimeout(5_000) { first(test) }

    private fun file(name: String?, text: String) = StatementFile(name, text.toByteArray())

    private fun picked(name: String?, text: String) = PickedFile { file(name, text) }

    private val november = "Date,Description,Amount\n2026-11-03,TROTRO,-5.00\n2026-11-04,SALARY,900.00\n"

    private val ofx = "OFXHEADER:100\nDATA:OFXSGML\nVERSION:102\n\n" +
        "<OFX><BANKMSGSRSV1><STMTTRNRS><STMTRS><CURDEF>GHS\n<BANKTRANLIST>\n" +
        "<STMTTRN><TRNTYPE>DEBIT<DTPOSTED>20261103<TRNAMT>-20.00<FITID>A1<NAME>SHOPRITE\n" +
        "</BANKTRANLIST></STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>\n"

    private fun importing(ledger: gh.moneytrack.core.Ledger, accountId: String?) = viewModels.keep {
        ImportViewModel(ledger, initialAccountId = accountId, today = { LocalDate.of(2026, 12, 2) }, zone = { ZoneOffset.UTC })
    }

    // --------------------------------------------------------------------- reading a file ----

    @Test
    fun `a file is OFX by its extension or its header, and CSV otherwise`() {
        assertEquals(StatementFormat.OFX, formatOf(file("Nov.OFX", "anything")))
        assertEquals(StatementFormat.OFX, formatOf(file("nov.qfx", "anything")))
        assertEquals(StatementFormat.OFX, formatOf(file("download.txt", ofx)))
        assertEquals(StatementFormat.OFX, formatOf(file(null, "<?xml version=\"1.0\"?><ofx>")))
        assertEquals(StatementFormat.CSV, formatOf(file("nov.csv", november)))
        assertEquals(StatementFormat.CSV, formatOf(file(null, "")))
    }

    @Test
    fun `a file is read whole up to the limit and refused one byte past it`() {
        assertContentEquals(ByteArray(0), readCapped(ByteArrayInputStream(ByteArray(0)), limit = 10))
        assertContentEquals(ByteArray(10) { 1 }, readCapped(ByteArrayInputStream(ByteArray(10) { 1 }), limit = 10))
        assertNull(readCapped(ByteArrayInputStream(ByteArray(11)), limit = 10))
        // Bigger than one buffer, to cross a read boundary.
        assertEquals(20_000, readCapped(ByteArrayInputStream(ByteArray(20_000)), limit = 20_000)!!.size)
    }

    // ------------------------------------------------------------------- guessing columns ----

    @Test
    fun `columns are found by their header words`() {
        val form = guessForm(listOf(listOf("Date", "Description", "Amount"), listOf("2026-11-03", "TROTRO", "-5.00")))

        assertEquals(MappingForm(skipRows = 0, hasHeader = true, date = 0, dateFormat = CsvDateFormat.YEAR_MONTH_DAY, amount = 2, label = 1), form)
    }

    @Test
    fun `title lines above the header are skipped, and debit and credit make two money columns`() {
        val rows = listOf(
            listOf("Account: 0012345"),
            listOf("Statement date: 01/11/2026"),
            listOf("Trans. Date", "Narration", "Debit Amount", "Credit Amount", "Balance", "Ref No"),
            listOf("13/11/2026", "TROTRO", "5.00", "", "95.00", "A1"),
        )

        val form = guessForm(rows)

        assertEquals(2, form.skipRows)
        assertEquals(0, form.date)
        assertEquals(CsvDateFormat.DAY_MONTH_YEAR, form.dateFormat)
        assertEquals(1, form.label)
        assertTrue(form.isSplit)
        assertEquals(2 to 3, form.moneyOut to form.moneyIn)
        assertNull(form.amount)
        assertEquals(4, form.balance)
        assertEquals(5, form.reference)
    }

    @Test
    fun `a file with no header it can recognise leaves every column to be chosen`() {
        assertEquals(MappingForm(hasHeader = false), guessForm(listOf(listOf("2026-11-03", "TROTRO", "-5.00"))))
        assertEquals(MappingForm(hasHeader = false), guessForm(emptyList()))
        // Split on the wrong delimiter, the header is one cell holding every word.
        assertEquals(MappingForm(hasHeader = false), guessForm(listOf(listOf("Date,Description,Amount"))))
    }

    @Test
    fun `the date order is read off the samples, day first when nothing says otherwise`() {
        assertEquals(CsvDateFormat.YEAR_MONTH_DAY, guessDateFormat(listOf("2026-11-03", "2026/11/04")))
        assertEquals(CsvDateFormat.DAY_MONTH_YEAR, guessDateFormat(listOf("03/11/2026", "13/11/2026")))
        assertEquals(CsvDateFormat.MONTH_DAY_YEAR, guessDateFormat(listOf("11/03/2026", "11/13/2026")))
        assertEquals(CsvDateFormat.DAY_MONTH_YEAR, guessDateFormat(listOf("03/11/2026")))
        assertEquals(CsvDateFormat.MONTH_DAY_YEAR, guessDateFormat(listOf("Nov 3, 2026")))
        assertEquals(CsvDateFormat.DAY_MONTH_YEAR, guessDateFormat(listOf("3 Nov 2026")))
        assertEquals(CsvDateFormat.DAY_MONTH_YEAR, guessDateFormat(listOf("", "yesterday")))
        assertEquals(CsvDateFormat.DAY_MONTH_YEAR, guessDateFormat(emptyList()))
    }

    // ------------------------------------------------------------------- checking a form ----

    private val complete = MappingForm(date = 0, label = 1, amount = 2)

    @Test
    fun `a form says what is still missing`() {
        fun reason(form: MappingForm) = (checkForm(form, CsvDelimiter.COMMA) as CheckedForm.Incomplete).reason
        assertEquals("Choose the column with the date.", reason(complete.copy(date = null)))
        assertEquals("Choose the column with the description.", reason(complete.copy(label = null)))
        assertEquals("Choose the column with the amount.", reason(complete.copy(amount = null)))
        assertEquals("Choose the column for money in.", reason(complete.copy(isSplit = true, moneyOut = 3)))
        assertEquals("Choose the column for money out.", reason(complete.copy(isSplit = true, moneyIn = 3)))
    }

    @Test
    fun `columns that would read the same cell twice are refused`() {
        fun isRefused(form: MappingForm) = checkForm(form, CsvDelimiter.COMMA) is CheckedForm.Incomplete
        assertTrue(isRefused(complete.copy(label = 0)))
        assertTrue(isRefused(complete.copy(amount = 0)))
        assertTrue(isRefused(complete.copy(isSplit = true, moneyIn = 2, moneyOut = 2)))
        assertTrue(isRefused(complete.copy(balance = 2)))
        assertTrue(isRefused(complete.copy(reference = 0)))
        // The payee may be the description: some statements have nothing better.
        assertIs<CheckedForm.Ready>(checkForm(complete.copy(counterparty = 1), CsvDelimiter.COMMA))
    }

    @Test
    fun `a complete form becomes the mapping, and a saved mapping comes back as the same form`() {
        val signed = CsvMappingDto(CsvDelimiter.SEMICOLON, 2u, true, 0u, CsvDateFormat.DAY_MONTH_YEAR, CsvAmountColumns.Signed(3u), 1u, 4u, null, 5u)
        val split = signed.copy(delimiter = CsvDelimiter.TAB, amount = CsvAmountColumns.Split(2u, 3u), balance = null, reference = 6u)

        listOf(signed, split).forEach { mapping ->
            assertEquals(CheckedForm.Ready(mapping), checkForm(formOf(mapping), mapping.delimiter))
        }
    }

    @Test
    fun `an import starts from the saved mapping only when its dates read`() {
        val rows = listOf(
            listOf("Date", "Description", "Amount", "Balance"),
            listOf("13/12/2026", "Transfer from Ama", "250.00", "1200.00"),
            listOf("25/12/2026", "Bolt ride", "-38.50", "1161.50"),
        )
        val dayFirst = CsvMappingDto(CsvDelimiter.COMMA, 0u, true, 0u, CsvDateFormat.DAY_MONTH_YEAR, CsvAmountColumns.Signed(2u), 1u, null, null, null)

        assertEquals(formOf(dayFirst), csvStart(CsvPreviewDto(CsvDelimiter.COMMA, rows, dayFirst), null).form)
        val misfit = csvStart(CsvPreviewDto(CsvDelimiter.COMMA, rows, dayFirst.copy(dateFormat = CsvDateFormat.YEAR_MONTH_DAY)), null)
        assertEquals(guessForm(rows), misfit.form)
        assertEquals(CsvDateFormat.DAY_MONTH_YEAR, misfit.form.dateFormat)
        assertEquals(guessForm(rows), csvStart(CsvPreviewDto(CsvDelimiter.COMMA, rows, null), null).form)
    }

    @Test
    fun `a saved delimiter is kept when its dates read and dropped when they don't`() {
        val byComma = listOf(listOf("Date", "Description", "Amount"), listOf("13/12/2026", "Bolt ride", "-38.50"))
        val bySemicolon = listOf(listOf("Date,Description,Amount"), listOf("13/12/2026,Bolt ride,-38.50"))
        val semicolon = CsvMappingDto(CsvDelimiter.SEMICOLON, 0u, true, 0u, CsvDateFormat.DAY_MONTH_YEAR, CsvAmountColumns.Signed(2u), 1u, null, null, null)

        // A day-first date followed by commas still reads: the date's own separators include them.
        assertEquals(
            CsvStart(CsvDelimiter.SEMICOLON, bySemicolon, formOf(semicolon)),
            csvStart(CsvPreviewDto(CsvDelimiter.COMMA, byComma, semicolon), CsvPreviewDto(CsvDelimiter.SEMICOLON, bySemicolon, semicolon)),
        )
        val monthFirst = semicolon.copy(dateFormat = CsvDateFormat.MONTH_DAY_YEAR)
        assertEquals(
            CsvStart(CsvDelimiter.COMMA, byComma, guessForm(byComma)),
            csvStart(CsvPreviewDto(CsvDelimiter.COMMA, byComma, monthFirst), CsvPreviewDto(CsvDelimiter.SEMICOLON, bySemicolon, monthFirst)),
        )
    }

    @Test
    fun `a file whose dates the saved mapping cannot read gets a fresh guess`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, account.id)
        viewModel.pick(picked("november.csv", november))
        viewModel.stage.reaches { it is ImportStage.Csv }
        viewModel.import()
        viewModel.stage.reaches { it is ImportStage.Done }
        viewModel.startOver()

        viewModel.pick(picked("december.csv", "Date,Description,Amount\n13/12/2026,BREAD,-2.00\n"))

        val next = viewModel.stage.reaches { it is ImportStage.Csv } as ImportStage.Csv
        assertEquals(CsvDateFormat.DAY_MONTH_YEAR, next.form.dateFormat, "guessed, not the saved year-first order")
    }

    // ------------------------------------------------------------------ showing the file ----

    @Test
    fun `columns are named by the header, or numbered without one`() {
        val rows = listOf(listOf("Bank statement"), listOf("Date", "", "Amount"), listOf("2026-11-03", "TROTRO", "-5", "extra"))

        assertEquals(listOf("Date", "Column 2", "Amount", "Column 4"), columnNames(rows, MappingForm(skipRows = 1)))
        assertEquals(listOf("Column 1", "Column 2", "Column 3", "Column 4"), columnNames(rows, MappingForm(hasHeader = false)))
        assertEquals(emptyList(), columnNames(emptyList(), MappingForm()))
    }

    @Test
    fun `the first lines read as the form would read them`() {
        val rows = listOf(
            listOf("Date", "Description", "Out", "In"),
            listOf("", "", "", ""),
            listOf("03/11/2026", "TROTRO", "5.00", ""),
            listOf("04/11/2026", "SALARY", "", "900.00"),
            listOf("05/11/2026", "ODD", "1.00", "2.00"),
            listOf("06/11/2026", "FOURTH", "1.00", ""),
        )
        val split = MappingForm(date = 0, label = 1, isSplit = true, moneyOut = 2, moneyIn = 3)

        assertEquals(
            listOf(SampleLine("03/11/2026", "TROTRO", "out 5.00"), SampleLine("04/11/2026", "SALARY", "in 900.00"), SampleLine("05/11/2026", "ODD", "2.00 / 1.00")),
            sampleLines(rows, split),
        )
        assertEquals("5.00", sampleLines(rows, MappingForm(date = 0, label = 1, amount = 2)).first().amount)
        assertEquals(SampleLine("", "", ""), sampleLines(rows, MappingForm(hasHeader = false)).first().copy(date = "", label = "", amount = ""))
    }

    @Test
    fun `the summary says what was new, what was seen before, and what was left out`() {
        fun imported(read: Int, added: Int, seen: Int, problems: List<LineProblemDto> = emptyList(), count: Int = problems.size) =
            ImportedDto(read.toUInt(), added.toUInt(), seen.toUInt(), count.toUInt(), problems)

        assertEquals("No lines could be read from this file.", importSummary(imported(0, 0, 0)))
        assertEquals("Read 1 line: 1 is new.", importSummary(imported(1, 1, 0)))
        assertEquals("Read 5 lines: 3 are new, 2 were already imported.", importSummary(imported(5, 3, 2)))
        assertEquals("Read 1 line: 0 are new, 1 was already imported.", importSummary(imported(1, 0, 1)))
        assertEquals(
            listOf("Line 7: `x` is not a date", "and 3 more"),
            problemLines(imported(1, 1, 0, listOf(LineProblemDto(7u, "`x` is not a date")), count = 4)),
        )
        assertEquals(listOf("Line 2: The amount is zero"), problemLines(imported(1, 1, 0, listOf(LineProblemDto(2u, "the amount is zero")))))
    }

    // ----------------------------------------------------------------------- the screen ----

    @Test
    fun `a CSV file is split, guessed, imported, and its mapping offered next time`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, account.id)

        viewModel.pick(picked("november.csv", november))
        val csv = viewModel.stage.reaches { it is ImportStage.Csv } as ImportStage.Csv
        assertEquals(CsvDelimiter.COMMA, csv.delimiter)
        assertEquals(MappingForm(date = 0, dateFormat = CsvDateFormat.YEAR_MONTH_DAY, amount = 2, label = 1), csv.form)

        viewModel.edit { it.copy(counterparty = 1) }
        viewModel.import()
        val done = viewModel.stage.reaches { it is ImportStage.Done } as ImportStage.Done
        assertEquals("november.csv", done.fileName)
        assertEquals(2u, done.imported.added)
        assertEquals(2u, ledger.inboxCount().total)

        viewModel.startOver()
        assertEquals(ImportStage.Empty, viewModel.stage.value)
        viewModel.pick(picked("december.csv", "Date,Description,Amount\n2026-12-01,BREAD,-2.00\n"))
        val next = viewModel.stage.reaches { it is ImportStage.Csv } as ImportStage.Csv
        assertEquals(1, next.form.counterparty, "the account's saved mapping, not a fresh guess")
    }

    @Test
    fun `the account's saved delimiter wins over the guess`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, account.id)
        viewModel.pick(picked("a.csv", "Date;Description;Amount\n2026-11-03;TROTRO;-5.00\n"))
        assertEquals(CsvDelimiter.SEMICOLON, (viewModel.stage.reaches { it is ImportStage.Csv } as ImportStage.Csv).delimiter)
        viewModel.import()
        viewModel.stage.reaches { it is ImportStage.Done }
        viewModel.startOver()

        viewModel.pick(picked("b.csv", november))

        val next = viewModel.stage.reaches { it is ImportStage.Csv } as ImportStage.Csv
        assertEquals(CsvDelimiter.SEMICOLON, next.delimiter)
        assertEquals(1, next.rows.first().size, "split on the saved delimiter")
    }

    @Test
    fun `choosing another delimiter splits the file again and guesses afresh`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, account.id)
        viewModel.pick(picked("a.csv", november))
        viewModel.stage.reaches { it is ImportStage.Csv }

        viewModel.changeDelimiter(CsvDelimiter.TAB)

        val tab = viewModel.stage.reaches { it is ImportStage.Csv && it.delimiter == CsvDelimiter.TAB } as ImportStage.Csv
        assertEquals(MappingForm(hasHeader = false), tab.form)
    }

    @Test
    fun `an OFX file needs no columns and imports as it is`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, account.id)

        viewModel.pick(picked("nov.ofx", ofx))
        viewModel.stage.reaches { it is ImportStage.Ofx }
        viewModel.import()

        val done = viewModel.stage.reaches { it is ImportStage.Done } as ImportStage.Done
        assertEquals(1u, done.imported.added)
    }

    @Test
    fun `a file named OFX that is not one is refused in words a person can act on`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, account.id)
        viewModel.pick(picked("nov.ofx", november))
        viewModel.stage.reaches { it is ImportStage.Ofx }

        viewModel.import()

        assertEquals("This is not an OFX file.", viewModel.problem.reaches { it != null })
        assertIs<ImportStage.Ofx>(viewModel.stage.value)
        assertEquals(0u, ledger.inboxCount().total)
    }

    @Test
    fun `an incomplete form says what is missing and imports nothing`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, account.id)
        viewModel.pick(picked("a.csv", november))
        viewModel.stage.reaches { it is ImportStage.Csv }

        viewModel.edit { it.copy(date = null) }
        viewModel.import()

        assertEquals("Choose the column with the date.", viewModel.problem.value)
        assertIs<ImportStage.Csv>(viewModel.stage.value)
        assertEquals(0u, ledger.inboxCount().total)
    }

    @Test
    fun `no file is read until an account is chosen`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, null)

        viewModel.pick(picked("a.csv", november))
        assertEquals("Choose the account this statement is for first.", viewModel.problem.value)
        assertEquals(ImportStage.Empty, viewModel.stage.value)

        viewModel.chooseAccount(account.id)
        viewModel.pick(picked("a.csv", november))
        viewModel.stage.reaches { it is ImportStage.Csv }
        assertNull(viewModel.problem.value)
    }

    @Test
    fun `a file too large or that will not open is refused before anything is read`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, account.id)

        viewModel.pick { null }
        assertTrue(viewModel.problem.reaches { it != null }!!.contains("larger than 5 MB"))

        viewModel.pick { throw IOException("revoked") }
        assertEquals("That file could not be opened.", viewModel.problem.reaches { it?.contains("opened") == true })
        assertEquals(ImportStage.Empty, viewModel.stage.value)
    }

    @Test
    fun `an account that is not there is said plainly`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = importing(ledger, "00000000-0000-7000-8000-000000000099")

        viewModel.pick(picked("a.csv", november))

        assertEquals("That account is no longer there. Choose another.", viewModel.problem.reaches { it != null })
        assertEquals(ImportStage.Empty, viewModel.stage.value)
    }

    @Test
    fun `the accounts offered are the ones a statement can go into`() = runBlocking {
        val ledger = testLedger.open()
        val wallet = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = importing(ledger, wallet.id)

        val offered = viewModel.accounts.reaches { it is gh.moneytrack.app.insights.Report.Ready }
        assertEquals(listOf(wallet.id), (offered as gh.moneytrack.app.insights.Report.Ready).value.map { it.id })
        assertEquals(wallet.id, viewModel.accountId.value)
    }

    @Test
    fun `a phone with no open dialog is told so`() = runBlocking {
        val viewModel = importing(testLedger.open(), accountId = null)

        viewModel.noFilePicker()

        assertEquals(NO_FILE_PICKER, viewModel.problem.value)
        assertEquals(ImportStage.Empty, viewModel.stage.value)
    }
}
