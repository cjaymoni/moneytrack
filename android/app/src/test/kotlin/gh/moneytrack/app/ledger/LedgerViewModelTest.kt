package gh.moneytrack.app.ledger

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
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

    @Test
    fun `refiling a row shows it under the new category`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val transport = ledger.categories().first { it.name == "Transport" }
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val row = ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 500, currency = "GHS", label = "Trotro")
        val viewModel = LedgerViewModel(ledger)
        viewModel.next { (it as? LedgerState.Showing)?.view?.past?.size == 1 }

        viewModel.refile(row.id, transport.id)

        viewModel.next { (it as? LedgerState.Showing)?.view?.past?.single()?.category == "Transport" }
        assertEquals(transport.id, ledger.transactions(account.id).single().categoryId)
    }

    @Test
    fun `a refiling that fails is told, not swallowed`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val row = ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 500, currency = "GHS", label = "Trotro")
        val viewModel = LedgerViewModel(ledger)

        viewModel.refile(row.id, "00000000-0000-0000-0000-000000000000")

        val notice = withTimeout(TIMEOUT_MILLIS) { viewModel.notice.first { it != null } }!!
        assertTrue(notice.startsWith("The category was not changed."), notice)
        viewModel.noticeShown()
        assertEquals(null, viewModel.notice.value)
    }

    @Test
    fun `a ledger that cannot be watched says so instead of crashing`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val viewModel = LedgerViewModel(ledger)

        val failed = viewModel.next { it is LedgerState.Failed } as LedgerState.Failed
        assertTrue(failed.reason.startsWith("The ledger could not be watched"), failed.reason)
    }

    @Test
    fun `a read that fails shows the failure, not an empty ledger`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = LedgerViewModel(ledger)
        viewModel.next { it is LedgerState.Showing }

        ledger.close()
        viewModel.choose(account.id)

        val failed = viewModel.next { it is LedgerState.Failed } as LedgerState.Failed
        assertTrue(failed.reason.startsWith("The ledger could not be read (account ${account.id})"), failed.reason)
    }

    private companion object {
        const val TIMEOUT_MILLIS = 5_000L
    }
}
