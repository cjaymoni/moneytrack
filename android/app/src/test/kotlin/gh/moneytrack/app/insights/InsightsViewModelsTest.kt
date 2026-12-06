package gh.moneytrack.app.insights

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import java.time.Clock
import java.time.Instant
import java.time.YearMonth
import java.time.ZoneId
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.TxStatus

class InsightsViewModelsTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val testLedger = TestLedger()
    private val viewModels = TestViewModels()
    private val clock = Clock.fixed(Instant.parse("2026-11-10T09:00:00Z"), ZoneId.of("Africa/Accra"))

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        testLedger.delete()
    }

    private suspend fun <T> StateFlow<Report<T>>.ready(test: (T) -> Boolean = { true }): T =
        withTimeout(TIMEOUT_MILLIS) { first { it is Report.Ready && test(it.value) } as Report.Ready<T> }.value

    @Test
    fun `spending moves back a month and never past this one, and re-reads on a write`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = viewModels.keep { SpendingViewModel(ledger, clock) }

        assertEquals(YearMonth.of(2026, 11), viewModel.report.ready().month)
        assertFalse(viewModel.canGoLater())
        viewModel.later()
        assertEquals(YearMonth.of(2026, 11), viewModel.month.value)

        viewModel.earlier()
        assertEquals(YearMonth.of(2026, 10), viewModel.report.ready { it.month == YearMonth.of(2026, 10) }.month)
        assertTrue(viewModel.canGoLater())
        viewModel.show(YearMonth.of(2027, 3))
        assertEquals(YearMonth.of(2026, 11), viewModel.month.value)

        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 500, currency = "GHS", label = "Fare", bookedAt = Instant.parse("2026-11-04T09:00:00Z"))
        val shown = viewModel.report.ready { it.breakdowns.single().spending.total.minorUnits == 500L }
        assertEquals("GHS", shown.breakdowns.single().currency)
    }

    @Test
    fun `trends follow the range and the picked month`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 700, currency = "GHS", label = "Fare", bookedAt = Instant.parse("2026-09-14T09:00:00Z"))
        val viewModel = viewModels.keep { TrendsViewModel(ledger, clock) }

        assertEquals(6, viewModel.trend.ready().single().months.size)
        viewModel.showMonths(12)
        assertEquals(12, viewModel.trend.ready { it.single().months.size == 12 }.single().months.size)
        assertFailsWith<IllegalArgumentException> { viewModel.showMonths(7) }

        viewModel.pick(YearMonth.of(2026, 9))
        val (month, days) = viewModel.daily.ready { it.first == YearMonth.of(2026, 9) }
        assertEquals(YearMonth.of(2026, 9), month)
        assertEquals(700L, days.single().total.minorUnits)
        assertEquals(700L, viewModel.spending.ready { it.month == YearMonth.of(2026, 9) }.breakdowns.single().spending.total.minorUnits)
        assertEquals(1, viewModel.balances.ready().size)
    }

    @Test
    fun `the forecast follows the window picked`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 1_000, currency = "GHS", label = "Dues", bookedAt = Instant.parse("2027-01-20T09:00:00Z"), status = TxStatus.PENDING)
        val viewModel = viewModels.keep { ForecastViewModel(ledger, clock) }

        val first = viewModel.report.ready()
        assertEquals(DEFAULT_FORECAST_DAYS, first.days)
        assertEquals(1, first.outlooks.single().points.size)

        viewModel.lookAhead(30)
        assertTrue(viewModel.report.ready { it.days == 30 }.outlooks.single().points.isEmpty())
        assertFailsWith<IllegalArgumentException> { viewModel.lookAhead(45) }
        Unit
    }

    @Test
    fun `a what-if switched on changes the forecast, and off again puts it back`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 15_000, currency = "GHS", label = "Rent", bookedAt = Instant.parse("2026-11-20T09:00:00Z"), status = TxStatus.PENDING)
        ledger.record(accountId = account.id, direction = Direction.IN, minorUnits = 30_000, currency = "GHS", label = "Salary", bookedAt = Instant.parse("2026-11-25T09:00:00Z"), status = TxStatus.PENDING)
        val viewModel = viewModels.keep { ForecastViewModel(ledger, clock) }

        val plain = viewModel.report.ready()
        val payAfter = plain.whatIfs.first { it.title == "Pay rent on 26 Nov" }
        assertEquals(-5_000L, plain.outlooks.single().low.minorUnits)
        assertTrue(plain.applied.isEmpty())

        viewModel.setWhatIf(payAfter.id, isOn = true)
        val changed = viewModel.report.ready { payAfter.id in it.applied }
        assertEquals(10_000L, changed.outlooks.single().low.minorUnits)
        assertEquals(plain.plannedIds, changed.plannedIds)

        viewModel.setWhatIf(payAfter.id, isOn = false)
        assertEquals(-5_000L, viewModel.report.ready { it.applied.isEmpty() }.outlooks.single().low.minorUnits)
    }

    @Test
    fun `a switch whose row has since been paid drops away`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        val rent = ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 15_000, currency = "GHS", label = "Rent", bookedAt = Instant.parse("2026-11-20T09:00:00Z"), status = TxStatus.PENDING)
        ledger.record(accountId = account.id, direction = Direction.IN, minorUnits = 30_000, currency = "GHS", label = "Salary", bookedAt = Instant.parse("2026-11-25T09:00:00Z"), status = TxStatus.PENDING)
        val viewModel = viewModels.keep { ForecastViewModel(ledger, clock) }
        val payAfter = viewModel.report.ready().whatIfs.first { it.id == "pay-after:${rent.id}" }

        viewModel.setWhatIf(payAfter.id, isOn = true)
        viewModel.report.ready { payAfter.id in it.applied }
        ledger.markHappened(rent.id)

        val shown = viewModel.report.ready { it.whatIfs.none { line -> line.id == payAfter.id } }
        assertTrue(shown.applied.isEmpty())
    }

    @Test
    fun `a forecast from a ledger that cannot be read says so`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val viewModel = viewModels.keep { ForecastViewModel(ledger, clock) }

        assertEquals(Report.Failed(INSIGHTS_UNREADABLE), viewModel.report.failed())
    }

    @Test
    fun `spending from a ledger that cannot be read says so`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val viewModel = viewModels.keep { SpendingViewModel(ledger, clock) }

        assertEquals(Report.Failed(INSIGHTS_UNREADABLE), viewModel.report.failed())
    }

    @Test
    fun `every trend from a ledger that cannot be read says so`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val viewModel = viewModels.keep { TrendsViewModel(ledger, clock) }

        for (report in listOf(viewModel.trend, viewModel.daily, viewModel.spending, viewModel.balances)) {
            assertEquals(Report.Failed(INSIGHTS_UNREADABLE), report.failed())
        }
    }

    @Test
    fun `figures for another month wait rather than show under this one`() {
        val october = Report.Ready(SpendingMonth(YearMonth.of(2026, 10), emptyList()))

        assertEquals(Report.Loading, october.about(YearMonth.of(2026, 11)) { it.month })
        assertEquals(october, october.about(YearMonth.of(2026, 10)) { it.month })
        assertEquals(Report.Failed("no"), Report.Failed("no").about(YearMonth.of(2026, 11)) { _: SpendingMonth -> YearMonth.of(2026, 10) })
    }

    private suspend fun <T> StateFlow<Report<T>>.failed(): Report<T> =
        withTimeout(TIMEOUT_MILLIS) { first { it is Report.Failed } }

    private companion object {
        const val TIMEOUT_MILLIS = 5_000L
    }
}
