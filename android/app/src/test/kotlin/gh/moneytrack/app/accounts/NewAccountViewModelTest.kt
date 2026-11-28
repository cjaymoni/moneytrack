package gh.moneytrack.app.accounts

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.AccountKind

class NewAccountViewModelTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val testLedger = TestLedger()
    private val viewModels = TestViewModels()

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        testLedger.delete()
    }

    @Test
    fun `an opened account is handed back and is in the ledger`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { NewAccountViewModel(ledger) }

        viewModel.setName("Telecel Cash")
        viewModel.setKind(AccountKind.MOMO)
        viewModel.setOpening("80")
        viewModel.save()
        val opened = withTimeout(5_000) { viewModel.state.first { it.opened != null } }.opened!!

        assertEquals("Telecel Cash", opened.name)
        assertEquals(8_000, opened.openingBalance.minorUnits)
        assertEquals(listOf(opened.id), ledger.accounts().map { it.id })
    }

    @Test
    fun `a refused form opens nothing`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { NewAccountViewModel(ledger) }

        viewModel.save()

        assertEquals(setOf(AccountField.NAME), viewModel.state.value.problems.keys)
        assertNull(viewModel.state.value.opened)
        assertTrue(ledger.accounts().isEmpty())
    }

    @Test
    fun `an account that fails to open keeps what was typed and says why`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { NewAccountViewModel(ledger) }
        viewModel.setName("Telecel Cash")
        viewModel.setOpening("80")
        ledger.close()

        viewModel.save()
        val failed = withTimeout(5_000) { viewModel.state.first { it.saveFailure != null } }

        assertTrue(failed.saveFailure!!.startsWith("The account was not opened."), failed.saveFailure)
        assertEquals(AccountFields(name = "Telecel Cash", opening = "80"), failed.fields)
        assertFalse(failed.isSaving)
        assertNull(failed.opened)
    }
}
