package gh.moneytrack.app.ledger

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import java.time.Clock
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.Direction

class LedgerViewModelTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val testLedger = TestLedger()
    private val viewModels = TestViewModels()

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        testLedger.delete()
    }

    private suspend fun LedgerViewModel.next(test: (LedgerState) -> Boolean): LedgerState =
        withTimeout(TIMEOUT_MILLIS) { state.first(test) }

    @Test
    fun `an empty ledger asks for an account, then shows it once one is opened`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }

        viewModel.next { it == LedgerState.NoAccounts }
        ledger.openAccount("Cash", AccountKind.CASH, "GHS", 5_000)

        val showing = viewModel.next { it is LedgerState.Showing } as LedgerState.Showing
        assertEquals("Cash", showing.account.name)
        assertEquals("50.00", showing.view.balance)
    }

    @Test
    fun `a write re-reads the open account`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 5_000)
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }
        viewModel.next { it is LedgerState.Showing }

        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 500, currency = "GHS", label = "Kenkey")

        val showing = viewModel.next { (it as? LedgerState.Showing)?.view?.past?.size == 1 } as LedgerState.Showing
        assertEquals("45.00", showing.view.balance)
    }

    @Test
    fun `choosing an account opens it, and an unknown one falls back to the first`() = runBlocking {
        val ledger = testLedger.open()
        val cash = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val bank = ledger.openAccount("GCB", AccountKind.BANK, "GHS", 0)
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }

        viewModel.choose(bank.id)
        assertEquals(bank.id, (viewModel.next { (it as? LedgerState.Showing)?.account?.id == bank.id } as LedgerState.Showing).account.id)

        viewModel.choose("00000000-0000-0000-0000-000000000000")
        assertEquals(cash.id, (viewModel.next { (it as? LedgerState.Showing)?.account?.id == cash.id } as LedgerState.Showing).account.id)
    }

    @Test
    fun `undoing a correction takes it out and the balance goes back`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 10_000)
        val adjustment = ledger.reconcile(account.id, uniffi.mt_ffi.MoneyDto(9_000, "GHS")).adjustment!!
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }
        viewModel.next { (it as? LedgerState.Showing)?.view?.past?.size == 1 }

        viewModel.undoCorrection(adjustment.id)

        viewModel.next { (it as? LedgerState.Showing)?.view?.past?.isEmpty() == true }
        assertEquals(10_000, ledger.balance(account.id).minorUnits)
    }

    @Test
    fun `an undo that fails is told, not swallowed`() = runBlocking {
        val ledger = testLedger.open()
        ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }

        viewModel.undoCorrection("00000000-0000-0000-0000-000000000000")

        val notice = withTimeout(TIMEOUT_MILLIS) { viewModel.notice.first { it != null } }!!
        assertEquals("That correction was not undone. Try again.", notice)
        viewModel.noticeShown()
        assertEquals(null, viewModel.notice.value)
    }

    @Test
    fun `a planned row that is due can be marked as paid, and then counts`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 5_000)
        val row = ledger.record(
            accountId = account.id, direction = Direction.OUT, minorUnits = 1_000, currency = "GHS", label = "Rent",
            bookedAt = java.time.Instant.now().minusSeconds(3_600), status = uniffi.mt_ffi.TxStatus.PENDING,
        )
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }
        val due = (viewModel.next { (it as? LedgerState.Showing)?.view?.past?.size == 1 } as LedgerState.Showing).view.past.single()
        assertTrue(due.isDue)
        assertEquals("50.00", (viewModel.state.value as LedgerState.Showing).view.balance)

        viewModel.markHappened(row.id)

        val settled = viewModel.next { (it as? LedgerState.Showing)?.view?.balance == "40.00" } as LedgerState.Showing
        assertFalse(settled.view.past.single().isDue)
    }

    @Test
    fun `marking a row that is not there is told, not swallowed`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }

        viewModel.markHappened("00000000-0000-0000-0000-000000000000")

        val notice = withTimeout(TIMEOUT_MILLIS) { viewModel.notice.first { it != null } }
        assertEquals("That was not marked as happened. Try again.", notice)
    }

    @Test
    fun `a ledger that cannot be watched says so instead of crashing`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }

        assertEquals(LedgerState.Failed(LEDGER_UNREADABLE), viewModel.next { it is LedgerState.Failed })
    }

    @Test
    fun `a read that fails shows the failure, not an empty ledger`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }
        viewModel.next { it is LedgerState.Showing }

        ledger.close()
        viewModel.choose(account.id)

        assertEquals(LedgerState.Failed(LEDGER_UNREADABLE), viewModel.next { it is LedgerState.Failed })
    }

    @Test
    fun `trying again after a failed read shows the ledger without waiting for a write`() = runBlocking {
        val ledger = testLedger.open()
        ledger.openAccount("Cash", AccountKind.CASH, "GHS", 5_000)
        val clock = BreakableClock()
        clock.isBroken = true
        val viewModel = viewModels.keep { LedgerViewModel(ledger, clock) }
        viewModel.next { it is LedgerState.Failed }

        clock.isBroken = false
        viewModel.retry()

        val showing = viewModel.next { it is LedgerState.Showing } as LedgerState.Showing
        assertEquals("50.00", showing.view.balance)
    }

    /** A clock whose reading fails while [isBroken]: a read failure that can be cured. */
    private class BreakableClock : Clock() {
        @Volatile
        var isBroken = false

        override fun instant(): Instant {
            check(!isBroken) { "the clock is broken for this test" }
            return Instant.now()
        }

        override fun getZone(): ZoneId = ZoneOffset.UTC

        override fun withZone(zone: ZoneId): Clock = throw UnsupportedOperationException("not needed here")
    }

    private companion object {
        const val TIMEOUT_MILLIS = 5_000L
    }

    @Test
    fun `a planned move settles as a pair and then deletes as a pair`() = runBlocking {
        val ledger = testLedger.open()
        val cash = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 5_000)
        val bank = ledger.openAccount("Bank", AccountKind.BANK, "GHS", 0)
        val legs = ledger.recordTransfer(
            cash.id, bank.id, 2_000, "GHS", "To Bank",
            bookedAt = Instant.now().minusSeconds(3_600), status = uniffi.mt_ffi.TxStatus.PENDING,
        )
        val transferId = legs[0].transferId!!
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }
        val due = (viewModel.next { (it as? LedgerState.Showing)?.view?.past?.size == 1 } as LedgerState.Showing).view.past.single()
        assertEquals(transferId, due.transferId)

        viewModel.settleMove(transferId)
        viewModel.next { (it as? LedgerState.Showing)?.view?.balance == "30.00" }
        assertEquals(2_000, ledger.balance(bank.id).minorUnits)

        viewModel.deleteMove(transferId)
        val emptied = viewModel.next { (it as? LedgerState.Showing)?.view?.past?.isEmpty() == true } as LedgerState.Showing
        assertEquals("50.00", emptied.view.balance)
        assertEquals(0, ledger.balance(bank.id).minorUnits)
    }

    @Test
    fun `deleting a move that is not there is told, not swallowed`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { LedgerViewModel(ledger) }

        viewModel.deleteMove("00000000-0000-0000-0000-000000000000")

        val notice = withTimeout(TIMEOUT_MILLIS) { viewModel.notice.first { it != null } }
        assertEquals("That move was not deleted. Try again.", notice)
    }
}
