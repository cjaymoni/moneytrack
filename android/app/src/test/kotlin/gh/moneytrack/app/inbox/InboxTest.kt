package gh.moneytrack.app.inbox

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.insights.INSIGHTS_UNREADABLE
import gh.moneytrack.app.insights.Report
import gh.moneytrack.core.Ledger
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.CandidateDto
import uniffi.mt_ffi.CsvAmountColumns
import uniffi.mt_ffi.CsvDateFormat
import uniffi.mt_ffi.CsvDelimiter
import uniffi.mt_ffi.CsvMappingDto
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.InboxDto
import uniffi.mt_ffi.InboxLineDto
import uniffi.mt_ffi.InboxSource
import uniffi.mt_ffi.InboxTwinDto
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.StatementFormat

class InboxTest {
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

    private val mapping = CsvMappingDto(CsvDelimiter.COMMA, 0u, true, 0u, CsvDateFormat.YEAR_MONTH_DAY, CsvAmountColumns.Signed(2u), 1u, null, null, null)

    private suspend fun Ledger.importRows(account: AccountDto, vararg rows: String, name: String = "november.csv") =
        importStatement(account.id, name, StatementFormat.CSV, ("Date,Description,Amount\n" + rows.joinToString("\n") + "\n").toByteArray(), mapping, LocalDate.of(2026, 12, 2), ZoneOffset.UTC)

    private suspend fun InboxViewModel.lines(test: (List<InboxLineDto>) -> Boolean = { true }): InboxData =
        (report.reaches { it is Report.Ready && test(it.value.inbox.lines) } as Report.Ready).value

    // -------------------------------------------------------------------- what is shown ----

    private fun line(id: String = "l1", categoryId: String? = null, fileName: String? = "nov.csv", lineNo: UInt? = 7u, twins: List<InboxTwinDto> = emptyList()) =
        InboxLineDto(
            id = id,
            source = InboxSource.CSV,
            fileName = fileName,
            lineNo = lineNo,
            candidate = CandidateDto(null, Direction.OUT, MoneyDto(500, "GHS"), "2026-11-03T00:00:00Z", "TROTRO", null, categoryId, 0u, null, null),
            suspects = emptyList(),
            twins = twins,
        )

    @Test
    fun `a line keeps its proposed category until one is chosen, and none is a choice`() {
        val proposed = line(categoryId = "transport")

        assertEquals("transport", categoryFor(proposed, emptyMap()))
        assertEquals("food", categoryFor(proposed, mapOf(proposed.id to "food")))
        assertNull(categoryFor(proposed, mapOf(proposed.id to null)))
        assertEquals("transport", categoryFor(proposed, mapOf("another" to null)))
    }

    @Test
    fun `where a line came from and what it may be twinned with are said plainly`() {
        assertEquals("nov.csv, line 7", origin(line()))
        assertEquals("nov.csv", origin(line(lineNo = null)))
        assertEquals("Line 7", origin(line(fileName = null)))
        assertNull(origin(line(fileName = null, lineNo = null)))

        val twinned = line(twins = listOf(InboxTwinDto("t1", "dec.csv", 2u, "TROTRO"), InboxTwinDto("t2", null, null, "TRO")))
        assertEquals(listOf("Also in dec.csv, line 2: TROTRO", "Also in another file: TRO"), twinText(twinned))
        assertFalse(isClear(twinned))
        assertTrue(isClear(line()))
    }

    @Test
    fun `a long inbox says how much of it is shown`() {
        assertNull(shownOf(InboxDto(1u, listOf(line()))))
        assertEquals("Showing the oldest 1 of 230.", shownOf(InboxDto(230u, listOf(line()))))
    }

    // ------------------------------------------------------------------------ decisions ----

    @Test
    fun `accepting a line adds it under the category chosen`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.importRows(account, "2026-11-03,TROTRO,-5.00")
        val viewModel = viewModels.keep { InboxViewModel(ledger) }
        val data = viewModel.lines { it.isNotEmpty() }
        val trotro = data.inbox.lines.single()
        val transport = data.categories.first { it.name == "Transport" }

        viewModel.choose(trotro, transport.id)
        viewModel.accept(trotro)

        viewModel.lines { it.isEmpty() }
        val row = ledger.transactions(account.id).single()
        assertEquals(transport.id, row.categoryId)
        assertEquals(500L, row.amount.minorUnits)
        assertEquals("Added “TROTRO” to the ledger.", viewModel.done.reaches { it != null }!!.sentence)
        assertTrue(viewModel.chosen.value.isEmpty(), "a settled line's choice is forgotten")
    }

    @Test
    fun `a proposed category is used unless the person clears it`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val transport = ledger.categories().first { it.name == "Transport" }
        // Months before, and a different fare: history to learn from, not a duplicate.
        ledger.record(account.id, Direction.OUT, 900, "GHS", "TROTRO", bookedAt = Instant.parse("2026-06-01T09:00:00Z"), categoryId = transport.id)
        ledger.importRows(account, "2026-11-03,TROTRO,-5.00", "2026-11-04,TROTRO,-6.00")
        val viewModel = viewModels.keep { InboxViewModel(ledger) }
        val (first, second) = viewModel.lines { it.size == 2 }.inbox.lines
        assertEquals(transport.id, first.candidate.categoryId)

        viewModel.accept(first)
        viewModel.lines { it.size == 1 }
        viewModel.choose(second, null)
        viewModel.accept(second)
        viewModel.lines { it.isEmpty() }

        val byAmount = ledger.transactions(account.id).associateBy { it.amount.minorUnits }
        assertEquals(transport.id, byAmount.getValue(500).categoryId)
        assertNull(byAmount.getValue(600).categoryId)
    }

    @Test
    fun `adding everything clear leaves a possible duplicate for a person to look at`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.record(account.id, Direction.OUT, 500, "GHS", "Trotro", bookedAt = Instant.parse("2026-11-03T08:00:00Z"))
        ledger.importRows(account, "2026-11-03,TROTRO,-5.00", "2026-11-20,BREAD,-2.00")
        val viewModel = viewModels.keep { InboxViewModel(ledger) }
        val lines = viewModel.lines { it.size == 2 }.inbox.lines

        viewModel.acceptClear(lines)

        val left = viewModel.lines { it.size == 1 }.inbox.lines.single()
        assertEquals("TROTRO", left.candidate.label)
        assertEquals("Added 1 to the ledger. 1 line needs a look first.", viewModel.done.reaches { it != null }!!.sentence)
        assertEquals(2, ledger.transactions(account.id).size)
    }

    @Test
    fun `a line matched to the row already in the ledger adds nothing`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val typed = ledger.record(account.id, Direction.OUT, 500, "GHS", "Trotro", bookedAt = Instant.parse("2026-11-03T08:00:00Z"))
        ledger.importRows(account, "2026-11-03,TROTRO,-5.00")
        val viewModel = viewModels.keep { InboxViewModel(ledger) }
        val line = viewModel.lines { it.isNotEmpty() }.inbox.lines.single()
        assertEquals(typed.id, line.suspects.single().transaction.id)

        viewModel.merge(line, typed.id)

        viewModel.lines { it.isEmpty() }
        assertEquals(listOf(typed), ledger.transactions(account.id))
    }

    @Test
    fun `removing a line is asked first, and the line stays gone when the file comes again`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.importRows(account, "2026-11-03,TROTRO,-5.00")
        val viewModel = viewModels.keep { InboxViewModel(ledger) }
        val line = viewModel.lines { it.isNotEmpty() }.inbox.lines.single()

        viewModel.reject()
        assertNull(viewModel.done.value, "nothing happens until a line is asked about")
        viewModel.askToReject(line.id)
        viewModel.askToReject(null)
        viewModel.reject()
        assertEquals(1u, ledger.inboxCount().total)

        viewModel.askToReject(line.id)
        viewModel.reject()
        viewModel.lines { it.isEmpty() }
        assertNull(viewModel.rejecting.value)
        assertTrue(ledger.transactions(account.id).isEmpty())
        assertEquals(1u, ledger.importRows(account, "2026-11-03,TROTRO,-5.00").alreadySeen)
        assertEquals(0u, ledger.inboxCount().total)
    }

    @Test
    fun `a decision on a line already settled elsewhere says what happened to it`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.importRows(account, "2026-11-03,TROTRO,-5.00")
        val viewModel = viewModels.keep { InboxViewModel(ledger) }
        val line = viewModel.lines { it.isNotEmpty() }.inbox.lines.single()
        ledger.rejectLine(line.id)

        viewModel.accept(line)

        assertEquals("Line 2 of november.csv has already been rejected.", viewModel.problem.reaches { it != null })
        assertTrue(ledger.transactions(account.id).isEmpty())
    }

    @Test
    fun `an inbox that cannot be read says so`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val viewModel = viewModels.keep { InboxViewModel(ledger) }

        assertEquals(Report.Failed(INSIGHTS_UNREADABLE), viewModel.report.reaches { it is Report.Failed })
    }
}
