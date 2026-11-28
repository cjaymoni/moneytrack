package gh.moneytrack.app.ledger

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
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

    @AfterTest
    fun cleanUp() = testLedger.delete()

    private suspend fun LedgerViewModel.next(test: (LedgerState) -> Boolean): LedgerState =
        withTimeout(TIMEOUT_MILLIS) { state.first(test) }

    @Test
    fun `an empty ledger asks for an account, then shows it once one is opened`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = LedgerViewModel(ledger)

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
        val viewModel = LedgerViewModel(ledger)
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
        val viewModel = LedgerViewModel(ledger)

        viewModel.choose(bank.id)
        assertEquals(bank.id, (viewModel.next { (it as? LedgerState.Showing)?.account?.id == bank.id } as LedgerState.Showing).account.id)

        viewModel.choose("00000000-0000-0000-0000-000000000000")
        assertEquals(cash.id, (viewModel.next { (it as? LedgerState.Showing)?.account?.id == cash.id } as LedgerState.Showing).account.id)
    }

    private companion object {
        const val TIMEOUT_MILLIS = 5_000L
    }
}
