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

    /** Waits for the account to be read, which is what the screen waits for before showing a form. */
    private suspend fun EntryViewModel.loaded(): EntryViewModel = apply {
        withTimeout(TIMEOUT_MILLIS) { state.first { it.account != null } }
    }

    @Test
    fun `a saved entry is in the ledger as typed`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("MTN MoMo", AccountKind.MOMO, "GHS", 0)
        val viewModel = EntryViewModel(ledger, account.id).loaded()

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
        val viewModel = EntryViewModel(ledger, account.id).loaded()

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
        val viewModel = EntryViewModel(ledger, account.id).loaded()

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
        val viewModel = EntryViewModel(ledger, account.id).loaded()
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
        val viewModel = EntryViewModel(ledger, account.id).loaded()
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
        val viewModel = EntryViewModel(ledger, account.id).loaded()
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
        val viewModel = EntryViewModel(ledger, account.id).loaded()
        viewModel.until { it.categories.isNotEmpty() }

        viewModel.setCategory(food.id)
        viewModel.setLabel("Trotro")

        // The suggestion still arrives, and is shown as known, but does not take the chip.
        val settled = viewModel.until { it.suggestion != null }
        assertEquals(transport.id, settled.suggestion?.categoryId)
        assertEquals(food.id, settled.fields.categoryId)
        assertNull(settled.suggestionReason)
    }

    @Test
    fun `an account that is not there closes the form, and saves nothing`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = EntryViewModel(ledger, "00000000-0000-0000-0000-000000000000")

        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.isAccountGone } }
        viewModel.setAmount("5")
        viewModel.setLabel("Trotro")
        viewModel.save()

        assertFalse(viewModel.state.value.isSaving)
        assertNull(viewModel.state.value.account)
    }

    @Test
    fun `an account that cannot be read says so`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        ledger.close()

        val viewModel = EntryViewModel(ledger, account.id)

        val failed = withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.accountFailure != null && it.categoryFailure != null } }
        assertTrue(failed.accountFailure!!.startsWith("The account ${account.id} could not be read"), failed.accountFailure)
        assertTrue(failed.categoryFailure!!.startsWith("Categories could not be read"), failed.categoryFailure)
        assertFalse(failed.isAccountGone)
    }

    @Test
    fun `a suggestion that fails is said, and the form is left as typed`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = EntryViewModel(ledger, account.id).loaded()
        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.categories.isNotEmpty() } }
        ledger.close()

        viewModel.setAmount("5")
        viewModel.setLabel("Trotro")
        val told = withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.suggestionNotice != null } }

        assertTrue(told.suggestionNotice!!.startsWith("No category could be suggested."), told.suggestionNotice)
        assertNull(told.suggestion)
        assertEquals("Trotro", told.fields.label)
        assertEquals("5", told.fields.amount)
        assertNull(told.fields.categoryId)
    }

    @Test
    fun `an entry that fails to save keeps what was typed and says why`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = EntryViewModel(ledger, account.id).loaded()
        viewModel.setAmount("5")
        viewModel.setLabel("Trotro")
        val typed = viewModel.state.value.fields
        ledger.close()

        viewModel.save()
        val failed = withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.saveFailure != null } }

        assertTrue(failed.saveFailure!!.startsWith("This entry was not saved."), failed.saveFailure)
        assertEquals(typed, failed.fields)
        assertFalse(failed.isSaving)
        assertFalse(failed.isSaved)
    }

    private companion object {
        const val TIMEOUT_MILLIS = 5_000L
    }
}
