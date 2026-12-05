package gh.moneytrack.app.reports

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.ui.NO_FILE_PICKER
import gh.moneytrack.app.ui.SaveTarget
import gh.moneytrack.core.Ledger
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.time.Instant
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.ReportDto

class ReportViewModelTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val phone = TestLedger()
    private val viewModels = TestViewModels()
    private val directory: File = Files.createTempDirectory("moneytrack-reports").toFile()
    private val scratch = directory.resolve("scratch")
    private val utc: ZoneId = ZoneOffset.UTC
    private val today = LocalDate.of(2026, 12, 5)

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        phone.delete()
        directory.deleteRecursively()
    }

    private suspend fun <T> StateFlow<T>.reaches(test: (T) -> Boolean): T = withTimeout(5_000) { first(test) }

    /** Remembers what it was asked to draw, and writes a marker so the copy can be checked. */
    private class FakePdf(val failure: Exception? = null) : ReportWriter {
        var drawn: Pair<ReportDto, ReportPeriod>? = null

        override fun write(report: ReportDto, period: ReportPeriod, to: File) {
            failure?.let { throw it }
            drawn = report to period
            to.writeText("pdf of ${period.title}")
        }
    }

    private class CopyTarget(val destination: File, val failure: IOException? = null) : SaveTarget {
        var discarded = false

        override suspend fun write(from: File) {
            failure?.let { throw it }
            from.copyTo(destination)
        }

        override suspend fun discard() {
            discarded = true
        }

        /** Asked to remove the file only if empty, as when nothing was written to it. */
        var discardedIfEmpty = false

        override suspend fun discardIfEmpty() {
            discardedIfEmpty = true
        }
    }

    private fun reports(ledger: Ledger, pdf: ReportWriter = FakePdf(), today: () -> LocalDate = { this.today }) =
        viewModels.keep { ReportViewModel(ledger, scratch, utc, pdf, today = today) }

    private suspend fun ReportViewModel.settled(): ReportStep {
        isBusy.reaches { !it }
        return step.value
    }

    private fun scratchFiles(): List<String> = scratch.listFiles().orEmpty().map { it.name }

    private suspend fun Ledger.withNovember() {
        val account = openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        record(account.id, Direction.OUT, 250, "GHS", "Kenkey", bookedAt = Instant.parse("2026-11-12T12:00:00Z"))
        record(account.id, Direction.IN, 400_000, "GHS", "Salary, November", bookedAt = Instant.parse("2026-11-01T08:00:00Z"))
    }

    @Test
    fun `a month's CSV is made, saved where chosen, and nothing is left behind`() = runBlocking {
        val ledger = phone.open()
        ledger.withNovember()
        val viewModel = reports(ledger)

        viewModel.start(YearMonth.of(2026, 11))
        viewModel.chooseFormat(ReportFormat.CSV)
        viewModel.make()
        val ready = viewModel.settled()

        assertEquals(ReportStep.ReadyToSave("moneytrack-report-2026-11.csv", ReportFormat.CSV), ready)
        val saved = directory.resolve("saved.csv")
        viewModel.save(CopyTarget(saved))
        assertEquals(ReportStep.Idle, viewModel.settled())
        assertEquals(ReportViewModel.SAVED, viewModel.done.value)
        val november = LocalDate.of(2026, 11, 1)
        assertEquals(ledger.reportCsv(november, november.withDayOfMonth(30), utc), saved.readText())
        assertTrue(saved.readText().contains("Salary, November"))
        assertEquals(emptyList(), scratchFiles())

        viewModel.doneShown()
        assertNull(viewModel.done.value)
    }

    @Test
    fun `a year's PDF is drawn from the year's report`() = runBlocking {
        val ledger = phone.open()
        ledger.withNovember()
        val pdf = FakePdf()
        val viewModel = reports(ledger, pdf)

        viewModel.start(YearMonth.of(2026, 11))
        viewModel.chooseKind(PeriodKind.YEAR)
        viewModel.make()
        assertEquals(ReportStep.ReadyToSave("moneytrack-report-2026.pdf", ReportFormat.PDF), viewModel.settled())

        val (report, period) = pdf.drawn!!
        assertEquals("2026-01-01", report.startsOn)
        assertEquals("2026-12-31", report.endsOn)
        assertEquals("2026", period.title)
        assertEquals(2, report.sections.single().rows.size)
        val saved = directory.resolve("saved.pdf")
        viewModel.save(CopyTarget(saved))
        viewModel.settled()
        assertEquals("pdf of 2026", saved.readText())
    }

    @Test
    fun `a report that cannot be made says so in the dialog and leaves no file`() = runBlocking {
        val viewModel = reports(phone.open(), FakePdf(failure = IllegalStateException("no canvas")))

        viewModel.start(YearMonth.of(2026, 11))
        viewModel.make()

        assertEquals(ReportStep.Choosing(ReportViewModel.NOT_MADE), viewModel.settled())
        assertEquals(emptyList(), scratchFiles())
        assertNull(viewModel.done.value)
    }

    @Test
    fun `a save that fails goes back to the choice, says so, and keeps no file`() = runBlocking {
        val viewModel = reports(phone.open())
        viewModel.start(YearMonth.of(2026, 11))
        viewModel.make()
        viewModel.settled()

        viewModel.save(CopyTarget(directory.resolve("never.pdf"), failure = IOException("Drive went away")))

        assertEquals(ReportStep.Choosing(ReportViewModel.NOT_SAVED), viewModel.settled())
        assertEquals(emptyList(), scratchFiles())
        assertEquals(YearMonth.of(2026, 11), viewModel.choice.value.month, "the choice is kept for another try")
    }

    @Test
    fun `closing the save dialog goes back to the choice and keeps nothing`() = runBlocking {
        val viewModel = reports(phone.open())
        viewModel.start(YearMonth.of(2026, 11))
        viewModel.make()
        viewModel.settled()

        viewModel.saveCancelled()

        assertEquals(ReportStep.Choosing(), viewModel.step.value)
        assertEquals(emptyList(), scratchFiles())
    }

    @Test
    fun `a save dialog answered after the process was replaced removes the empty file`() = runBlocking {
        val viewModel = reports(phone.open())
        val target = CopyTarget(directory.resolve("orphan.pdf"))

        viewModel.save(target)

        assertEquals(ReportStep.Choosing(ReportViewModel.NO_LONGER_READY), viewModel.step.value)
        withTimeout(5_000) { while (!target.discardedIfEmpty) kotlinx.coroutines.delay(10) }
        assertTrue(!target.discarded, "nothing was written, so a file the person chose to overwrite must not be removed outright")
    }

    @Test
    fun `cancelling closes the dialog and removes a made report`() = runBlocking {
        val viewModel = reports(phone.open())
        viewModel.start(YearMonth.of(2026, 11))
        viewModel.make()
        viewModel.settled()

        viewModel.cancel()

        assertEquals(ReportStep.Idle, viewModel.step.value)
        assertEquals(emptyList(), scratchFiles())
    }

    @Test
    fun `the choice starts on the asked month, never one that has not started`() = runBlocking {
        val viewModel = reports(phone.open())

        viewModel.start(YearMonth.of(2027, 3))
        assertEquals(YearMonth.of(2026, 12), viewModel.choice.value.month)
        assertTrue(!viewModel.canGoLater())
        viewModel.later()
        assertEquals(YearMonth.of(2026, 12), viewModel.choice.value.month)

        viewModel.earlier()
        assertEquals(YearMonth.of(2026, 11), viewModel.choice.value.month)
        assertTrue(viewModel.canGoLater())
    }

    @Test
    fun `the format chosen last time is kept for the next report`() = runBlocking {
        val viewModel = reports(phone.open())
        viewModel.start(YearMonth.of(2026, 11))
        viewModel.chooseFormat(ReportFormat.CSV)
        viewModel.cancel()

        viewModel.start(YearMonth.of(2026, 10))

        assertEquals(ReportFormat.CSV, viewModel.choice.value.format)
        assertEquals(YearMonth.of(2026, 10), viewModel.choice.value.month)
    }

    @Test
    fun `making is ignored unless the dialog is open`() = runBlocking {
        val pdf = FakePdf()
        val viewModel = reports(phone.open(), pdf)

        viewModel.make()

        assertEquals(ReportStep.Idle, viewModel.settled())
        assertNull(pdf.drawn)
    }

    @Test
    fun `reports left by a process that died are cleared`() = runBlocking {
        scratch.mkdirs()
        scratch.resolve("report-old.pdf").writeText("left over")
        val viewModel = reports(phone.open())

        viewModel.start(YearMonth.of(2026, 11))
        viewModel.make()
        viewModel.settled()

        assertEquals(1, scratchFiles().size)
        assertTrue(scratchFiles().none { it == "report-old.pdf" })
    }

    @Test
    fun `a save dialog answered while a report is still being made removes the empty file`() = runBlocking {
        val viewModel = reports(phone.open())
        viewModel.start(YearMonth.of(2026, 11))
        viewModel.make()
        assertTrue(viewModel.isBusy.value)
        val target = CopyTarget(directory.resolve("early.pdf"))

        viewModel.save(target)

        withTimeout(5_000) { while (!target.discardedIfEmpty) kotlinx.coroutines.delay(10) }
        assertTrue(!target.discarded, "nothing was written, so a file the person chose to overwrite must not be removed outright")
        assertEquals(ReportStep.ReadyToSave("moneytrack-report-2026-11.pdf", ReportFormat.PDF), viewModel.settled())
    }

    @Test
    fun `a phone with no save dialog goes back to the choice, says so, and keeps nothing`() = runBlocking {
        val viewModel = reports(phone.open())
        viewModel.start(YearMonth.of(2026, 11))
        viewModel.make()
        viewModel.settled()

        viewModel.noFilePicker()

        assertEquals(ReportStep.Choosing(NO_FILE_PICKER), viewModel.step.value)
        assertEquals(emptyList(), scratchFiles())
    }

    @Test
    fun `leaving the screen with a report made removes it`() = runBlocking {
        val viewModel = reports(phone.open())
        viewModel.start(YearMonth.of(2026, 11))
        viewModel.make()
        viewModel.settled()
        assertEquals(1, scratchFiles().size)

        viewModels.clear()

        assertEquals(emptyList(), scratchFiles())
    }

    @Test
    fun `a month that is no longer offered, the clock having gone back, is refused before any work`() = runBlocking {
        var clock = today
        val pdf = FakePdf()
        val viewModel = reports(phone.open(), pdf, today = { clock })
        viewModel.start(YearMonth.of(2026, 12))
        clock = LocalDate.of(2026, 11, 20)

        viewModel.make()

        assertEquals(ReportStep.Choosing(ReportViewModel.NOT_OFFERED), viewModel.settled())
        assertNull(pdf.drawn)
        assertEquals(emptyList(), scratchFiles())
    }
}
