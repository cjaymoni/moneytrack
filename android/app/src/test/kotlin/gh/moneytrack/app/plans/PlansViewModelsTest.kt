package gh.moneytrack.app.plans

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.insights.INSIGHTS_UNREADABLE
import gh.moneytrack.app.insights.Report
import java.time.Clock
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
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
import uniffi.mt_ffi.BudgetLevel
import uniffi.mt_ffi.BudgetPeriod
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.RecurrenceFreq
import uniffi.mt_ffi.TxStatus

class PlansViewModelsTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val testLedger = TestLedger()
    private val viewModels = TestViewModels()
    private val clock = Clock.fixed(Instant.parse("2026-11-20T09:00:00Z"), ZoneId.of("Africa/Accra"))

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        testLedger.delete()
    }

    private suspend fun <T> StateFlow<Report<T>>.ready(test: (T) -> Boolean = { true }): T =
        withTimeout(TIMEOUT_MILLIS) { first { it is Report.Ready && test(it.value) } as Report.Ready<T> }.value

    private suspend fun <T> StateFlow<T>.reaches(test: (T) -> Boolean): T = withTimeout(TIMEOUT_MILLIS) { first(test) }

    @Test
    fun `a budget set from the form shows where spending stands`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 85_000, currency = "GHS", label = "Shopping", bookedAt = Instant.parse("2026-11-05T09:00:00Z"))
        val viewModel = viewModels.keep { BudgetsViewModel(ledger, clock) }
        val data = viewModel.report.ready()
        assertEquals(listOf("GHS"), data.currencies)

        viewModel.setLimit("1000")
        viewModel.add(data.currencies)

        val view = viewModel.report.ready { it.views.isNotEmpty() }.views.single()
        assertEquals("All spending", view.name)
        assertEquals(BudgetLevel.WARNING, view.now!!.level)
        assertEquals("", viewModel.form.value.limit)
    }

    @Test
    fun `a limit that will not read, or of nothing, is refused in the form`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { BudgetsViewModel(ledger, clock) }

        viewModel.setLimit("1,000")
        viewModel.add(listOf("GHS"))
        assertEquals("Enter the amount as digits, like 12.50 — no commas.", viewModel.form.value.problem)

        viewModel.setLimit("0")
        viewModel.add(listOf("GHS"))
        assertEquals("Enter an amount above zero.", viewModel.form.value.problem)
    }

    @Test
    fun `a second budget on the same scope is refused in the store's words`() = runBlocking {
        val ledger = testLedger.open()
        ledger.createBudget(null, BudgetPeriod.MONTHLY, 50_000, "GHS", 8_000, LocalDate.of(2026, 11, 20))
        val viewModel = viewModels.keep { BudgetsViewModel(ledger, clock) }

        viewModel.setLimit("700")
        viewModel.add(listOf("GHS"))

        val refused = viewModel.form.reaches { it.problem != null && !it.isSaving }
        assertEquals("There is already a monthly GHS cap on this; change that one instead.", refused.problem)
    }

    @Test
    fun `a limit is changed and removed from its row`() = runBlocking {
        val ledger = testLedger.open()
        ledger.createBudget(null, BudgetPeriod.MONTHLY, 50_000, "GHS", 8_000, LocalDate.of(2026, 11, 20))
        val viewModel = viewModels.keep { BudgetsViewModel(ledger, clock) }
        val view = viewModel.report.ready { it.views.isNotEmpty() }.views.single()

        viewModel.toggleEditing(view)
        assertEquals("500.00", viewModel.edit.value!!.limit)
        viewModel.setEditLimit("600")
        viewModel.saveEdit()
        viewModel.edit.reaches { it == null }
        assertEquals(60_000L, viewModel.report.ready { it.views.single().budget.cap.minorUnits == 60_000L }.views.single().budget.cap.minorUnits)

        viewModel.toggleEditing(viewModel.report.value.let { (it as Report.Ready).value.views.single() })
        viewModel.remove()
        assertTrue(viewModel.report.ready { it.views.isEmpty() }.views.isEmpty())
    }

    @Test
    fun `a series from the form writes its planned rows, and stopping it removes what is to come`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        // The real date, not the fixed one: stopping removes rows after the store's own now,
        // which is the wall clock, so a fixed date here is overtaken by the calendar.
        val realClock = Clock.system(clock.zone)
        val startsOn = LocalDate.now(realClock).plusDays(10)
        val viewModel = viewModels.keep { RecurringViewModel(ledger, realClock) }
        val data = viewModel.report.ready()

        viewModel.setAmount("1500")
        viewModel.setLabel("Rent")
        viewModel.setStartsOn(startsOn)
        viewModel.add(data)

        val view = viewModel.report.ready { it.views.isNotEmpty() }.views.single()
        assertEquals("Rent", view.rule.label)
        assertEquals(startsOn.toString(), view.nextOn)
        assertEquals(RecurrenceFreq.MONTHLY, view.rule.freq)
        assertTrue(ledger.transactions(account.id).all { it.status == TxStatus.PENDING && it.recurringId == view.rule.id })

        viewModel.askToStop(view.rule.id)
        viewModel.stop()
        viewModel.report.ready { it.views.isEmpty() }
        assertTrue(ledger.transactions(account.id).isEmpty())
        // The list can refresh from the store's commit before the stop clears its question.
        viewModel.isStopping.reaches { !it }
        assertNull(viewModel.stopping.value)
        assertNull(viewModel.stopProblem.value)
    }

    @Test
    fun `a series needs a description or a category`() = runBlocking {
        val ledger = testLedger.open()
        ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = viewModels.keep { RecurringViewModel(ledger, clock) }
        val data = viewModel.report.ready { it.accounts.isNotEmpty() }

        viewModel.setAmount("1500")
        viewModel.add(data)

        assertEquals("Say what it is, like “Rent”, or pick a category.", viewModel.form.value.problem)
    }

    @Test
    fun `budgets and series from a ledger that cannot be read say so`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val budgets = viewModels.keep { BudgetsViewModel(ledger, clock) }
        val series = viewModels.keep { RecurringViewModel(ledger, clock) }

        assertEquals(Report.Failed(INSIGHTS_UNREADABLE), budgets.report.reaches { it is Report.Failed })
        assertEquals(Report.Failed(INSIGHTS_UNREADABLE), series.report.reaches { it is Report.Failed })
    }

    private companion object {
        const val TIMEOUT_MILLIS = 5_000L
    }
}
