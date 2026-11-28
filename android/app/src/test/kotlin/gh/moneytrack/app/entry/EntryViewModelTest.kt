package gh.moneytrack.app.entry

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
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
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.TxStatus

class EntryViewModelTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val testLedger = TestLedger()

    @AfterTest
    fun cleanUp() = testLedger.delete()

    @Test
    fun `a saved entry is in the ledger as typed`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("MTN MoMo", AccountKind.MOMO, "GHS", 0)
        val viewModel = EntryViewModel(ledger, account)

        viewModel.setDirection(Direction.IN)
        viewModel.setAmount("250")
        viewModel.setLabel("Sold the old phone")
        viewModel.setCounterparty("Kofi")
        viewModel.save()
        withTimeout(5_000) { viewModel.state.first { it.isSaved } }

        val row = ledger.transactions(account.id).single()
        assertEquals(25_000, row.amount.minorUnits)
        assertEquals(Direction.IN, row.direction)
        assertEquals("Sold the old phone", row.label)
        assertEquals("Kofi", row.counterparty)
        assertEquals(TxStatus.CONFIRMED, row.status)
    }

    @Test
    fun `a refused form writes nothing, and fixing a field clears its problem`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = EntryViewModel(ledger, account)

        viewModel.setAmount("5")
        viewModel.save()

        val refused = viewModel.state.value
        assertEquals(setOf(EntryField.LABEL), refused.problems.keys)
        assertFalse(refused.isSaving)
        assertTrue(ledger.transactions(account.id).isEmpty())

        viewModel.setLabel("Trotro")
        assertNull(viewModel.state.value.problems[EntryField.LABEL])
    }

    @Test
    fun `a later date makes a planned entry`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("GCB", AccountKind.BANK, "GHS", 0)
        val viewModel = EntryViewModel(ledger, account)

        viewModel.setAmount("1400")
        viewModel.setLabel("Rent")
        viewModel.setDate(viewModel.state.value.today.plusDays(5))
        viewModel.save()
        withTimeout(5_000) { viewModel.state.first { it.isSaved } }

        assertEquals(TxStatus.PENDING, ledger.transactions(account.id).single().status)
    }

    @Test
    fun `amount and a category is enough, and the row is called by the category`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = EntryViewModel(ledger, account)
        val categories = withTimeout(5_000) { viewModel.state.first { it.categories.isNotEmpty() } }.categories
        val transport = categories.first { it.name == "Transport" }

        viewModel.setAmount("5")
        viewModel.setCategory(transport.id)
        viewModel.save()
        withTimeout(5_000) { viewModel.state.first { it.isSaved } }

        val row = ledger.transactions(account.id).single()
        assertEquals("Transport", row.label)
        assertEquals(transport.id, row.categoryId)
    }

    @Test
    fun `choosing a category clears the complaint about a missing label`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = EntryViewModel(ledger, account)
        val categories = withTimeout(5_000) { viewModel.state.first { it.categories.isNotEmpty() } }.categories

        viewModel.setAmount("5")
        viewModel.save()
        assertTrue(EntryField.LABEL in viewModel.state.value.problems)

        viewModel.setCategory(categories.first().id)
        assertFalse(EntryField.LABEL in viewModel.state.value.problems)
    }

    private suspend fun EntryViewModel.until(test: (EntryState) -> Boolean): EntryState =
        withTimeout(5_000) { state.first(test) }

    @Test
    fun `typing a label filed before chooses its category and says why`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val transport = ledger.categories().first { it.name == "Transport" }
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 500, currency = "GHS", label = "Trotro", categoryId = transport.id)
        val viewModel = EntryViewModel(ledger, account)
        viewModel.until { it.categories.isNotEmpty() }

        viewModel.setLabel("Trotro")

        val suggested = viewModel.until { it.fields.categoryId == transport.id }
        assertEquals("Transport, as you filed it last time.", suggested.suggestionReason)

        // Typing on to something never seen takes back what only a suggestion chose.
        viewModel.setLabel("Trotro to Kumasi")
        val moved = viewModel.until { it.fields.label == "Trotro to Kumasi" && it.fields.categoryId == null }
        assertNull(moved.suggestionReason)
    }

    @Test
    fun `a category chosen by hand is never overridden by a suggestion`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val categories = ledger.categories()
        val transport = categories.first { it.name == "Transport" }
        val food = categories.first { it.name == "Food & groceries" }
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 500, currency = "GHS", label = "Trotro", categoryId = transport.id)
        val viewModel = EntryViewModel(ledger, account)
        viewModel.until { it.categories.isNotEmpty() }

        viewModel.setCategory(food.id)
        viewModel.setLabel("Trotro")

        // The suggestion still arrives, and is shown as known, but does not take the chip.
        val settled = viewModel.until { it.suggestion != null }
        assertEquals(transport.id, settled.suggestion?.categoryId)
        assertEquals(food.id, settled.fields.categoryId)
        assertNull(settled.suggestionReason)
    }
}
