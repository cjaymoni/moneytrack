package gh.moneytrack.app.ledger

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.ui.MINUS
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.AccountKind

class CountItTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val testLedger = TestLedger()
    private val viewModels = TestViewModels()

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        testLedger.delete()
    }

    private suspend fun CountItViewModel.settles(test: (CountState) -> Boolean) = withTimeout(5_000) { state.first(test) }

    @Test
    fun `a count below the ledger adds an adjustment that undo takes back`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 38_000)
        val viewModel = viewModels.keep { CountItViewModel(ledger, account.id, "GHS") }

        viewModel.open()
        viewModel.setTyped("340")
        viewModel.count()

        val counted = viewModel.settles { it.result != null && !it.isSaving }
        assertEquals("The balance here was 380.00; you entered 340.00. Added an adjustment of ${MINUS}40.00.", countSentence(counted.result!!))
        assertEquals("", counted.typed)
        assertEquals(1, ledger.transactions(account.id).size)

        viewModel.undo()
        val undone = viewModel.settles { it.result == CountResult.Undone }
        assertEquals("Undone. The balance is back to what it was.", countSentence(undone.result!!))
        assertTrue(ledger.transactions(account.id).isEmpty())
    }

    @Test
    fun `a count that agrees writes nothing and says so`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 38_000)
        val viewModel = viewModels.keep { CountItViewModel(ledger, account.id, "GHS") }

        viewModel.setTyped("380.00")
        viewModel.count()

        val agreed = viewModel.settles { it.result != null }
        assertEquals("Already right: the balance here is also 380.00 GHS.", countSentence(agreed.result!!))
        assertTrue(ledger.transactions(account.id).isEmpty())
    }

    @Test
    fun `a count that will not read is refused in the form`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = viewModels.keep { CountItViewModel(ledger, account.id, "GHS") }

        viewModel.setTyped("1,000")
        viewModel.count()

        assertEquals("Enter the amount as digits, like 12.50 — no commas.", viewModel.state.value.problem)
    }

    @Test
    fun `an undo that fails says so and can be tried again`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 38_000)
        val viewModel = viewModels.keep { CountItViewModel(ledger, account.id, "GHS") }
        viewModel.open()
        viewModel.setTyped("340")
        viewModel.count()
        viewModel.settles { it.result is CountResult.Adjusted }
        ledger.close()

        viewModel.undo()

        val failed = viewModel.settles { it.problem != null && !it.isUndoing }
        assertEquals("It was not taken back. Try again.", failed.problem)
        assertTrue(failed.result is CountResult.Adjusted, "Undo is still offered")
    }

    @Test
    fun `a count against a ledger that cannot be written says so`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        val viewModel = viewModels.keep { CountItViewModel(ledger, account.id, "GHS") }
        ledger.close()

        viewModel.setTyped("10")
        viewModel.count()

        assertEquals("The balance was not updated. Try again.", viewModel.settles { it.problem != null && !it.isSaving }.problem)
    }
}
