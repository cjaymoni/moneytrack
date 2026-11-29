package gh.moneytrack.app.sorting

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.insights.INSIGHTS_UNREADABLE
import gh.moneytrack.app.insights.Report
import java.time.Instant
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
import uniffi.mt_ffi.MatchedField

class SortingTest {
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

    @Test
    fun `rows group by payee, ignoring case, never mixing money in with out`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        suspend fun row(label: String, counterparty: String?, direction: Direction, at: String) =
            ledger.record(accountId = account.id, direction = direction, minorUnits = 100, currency = "GHS", label = label, counterparty = counterparty, bookedAt = Instant.parse(at))
        row("Ride", "Bolt", Direction.OUT, "2026-11-01T09:00:00Z")
        row("Ride", " bolt ", Direction.OUT, "2026-11-02T09:00:00Z")
        row("Refund", "Bolt", Direction.IN, "2026-11-03T09:00:00Z")
        row("Kenkey", null, Direction.OUT, "2026-11-04T09:00:00Z")

        val groups = groupByPayee(ledger.uncategorised())

        assertEquals(3, groups.size)
        val bolt = groups.first()
        assertEquals("bolt", bolt.payee, "the newest row's spelling, trimmed")
        assertEquals(2, bolt.rows.size)
        assertEquals(MatchedField.COUNTERPARTY, bolt.field)
        assertEquals("2 transactions · money out", groupSummary(bolt))
        assertEquals(MatchedField.LABEL, groups.first { it.payee == "Kenkey" }.field)
    }

    @Test
    fun `filing a group files every row, learns the payee, and undo unfiles them`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        repeat(2) { ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 900, currency = "GHS", label = "Ride", counterparty = "Bolt") }
        val viewModel = viewModels.keep { SortViewModel(ledger) }
        val data = (viewModel.report.reaches { it is Report.Ready && (it as Report.Ready).value.groups.isNotEmpty() } as Report.Ready).value
        val transport = data.categories.first { it.name == "Transport" }

        viewModel.file(data.groups.single(), transport, "Transport")

        val emptied = viewModel.report.reaches { it is Report.Ready && (it as Report.Ready).value.groups.isEmpty() }
        assertTrue((emptied as Report.Ready).value.groups.isEmpty())
        assertEquals("Transport", viewModel.filed.value!!.categoryName)
        assertEquals(transport.id, ledger.suggestCategory("Ride home", "Bolt", Direction.OUT).categoryId)

        viewModel.undo()
        viewModel.filed.reaches { it == null }
        assertTrue(ledger.transactions(account.id).all { it.categoryId == null })
    }

    @Test
    fun `an unticked box files without learning`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 900, currency = "GHS", label = "Ride", counterparty = "Bolt")
        val viewModel = viewModels.keep { SortViewModel(ledger) }
        val data = (viewModel.report.reaches { it is Report.Ready && (it as Report.Ready).value.groups.isNotEmpty() } as Report.Ready).value
        val group = data.groups.single()

        viewModel.setRemember(group, false)
        viewModel.file(group, data.categories.first { it.name == "Transport" }, "Transport")
        viewModel.filed.reaches { it != null }

        val suggested = ledger.suggestCategory("Something else", "Bolt", Direction.OUT)
        assertEquals(uniffi.mt_ffi.VerdictBasis.HISTORY, suggested.basis, "no rule was learned; history still remembers the filing")
    }

    @Test
    fun `a filing that fails says so and leaves the chips usable`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 900, currency = "GHS", label = "Ride", counterparty = "Bolt")
        val viewModel = viewModels.keep { SortViewModel(ledger) }
        val data = (viewModel.report.reaches { it is Report.Ready && (it as Report.Ready).value.groups.isNotEmpty() } as Report.Ready).value
        ledger.close()

        viewModel.file(data.groups.single(), data.categories.first { it.name == "Transport" }, "Transport")

        assertEquals("Those were not filed. Try again.", viewModel.problem.reaches { it != null })
        assertEquals(false, viewModel.isBusy.reaches { !it })
        assertNull(viewModel.filed.value)
    }

    @Test
    fun `an undo whose rows have gone lets go instead of failing for ever`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val ride = ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 900, currency = "GHS", label = "Ride", counterparty = "Bolt")
        val viewModel = viewModels.keep { SortViewModel(ledger) }
        val data = (viewModel.report.reaches { it is Report.Ready && (it as Report.Ready).value.groups.isNotEmpty() } as Report.Ready).value
        viewModel.file(data.groups.single(), data.categories.first { it.name == "Transport" }, "Transport")
        viewModel.filed.reaches { it != null }
        ledger.deleteTransaction(ride.id)

        viewModel.undo()

        assertEquals("That filing can't be undone any more: one of its transactions has since been deleted.", viewModel.problem.reaches { it != null })
        assertNull(viewModel.filed.value)
    }

    @Test
    fun `a group too big for one filing goes in batches`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        repeat(MOST_FILED + 3) { ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 100, currency = "GHS", label = "Fare", counterparty = "Trotro") }
        val viewModel = viewModels.keep { SortViewModel(ledger) }
        val data = (viewModel.report.reaches { it is Report.Ready && (it as Report.Ready).value.groups.isNotEmpty() } as Report.Ready).value

        viewModel.file(data.groups.single(), data.categories.first { it.name == "Transport" }, "Transport")

        assertEquals(MOST_FILED + 3, viewModel.filed.reaches { it != null }!!.count)
        assertTrue(ledger.uncategorised().isEmpty())
    }

    @Test
    fun `sorting from a ledger that cannot be read says so`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val viewModel = viewModels.keep { SortViewModel(ledger) }

        assertEquals(Report.Failed(INSIGHTS_UNREADABLE), viewModel.report.reaches { it is Report.Failed })
        assertNull(viewModel.filed.value)
    }
}
