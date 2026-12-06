package gh.moneytrack.app.entry

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import java.time.Clock
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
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
    private val viewModels = TestViewModels()

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        testLedger.delete()
    }

    /** Waits for the account to be read, which is what the screen waits for before showing a form. */
    private suspend fun EntryViewModel.loaded(): EntryViewModel = apply {
        withTimeout(TIMEOUT_MILLIS) { state.first { it.account != null } }
    }

    @Test
    fun `a saved entry is in the ledger as typed`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("MTN MoMo", AccountKind.MOMO, "GHS", 0)
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()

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
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()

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
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()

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
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()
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
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()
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
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()
        viewModel.until { it.categories.isNotEmpty() }

        viewModel.setLabel("Trotro")

        val suggested = viewModel.until { it.fields.categoryId == transport.id }
        assertEquals("Transport, as you filed it last time.", suggested.suggestionReason)
        assertEquals("Transport, as you filed it last time.", suggested.categoryLine)

        // Typing on to something never seen takes back what only a suggestion chose.
        viewModel.setLabel("Trotro to Kumasi")
        val moved = viewModel.until { it.fields.label == "Trotro to Kumasi" && it.fields.categoryId == null }
        assertNull(moved.suggestionReason)
        assertNull(moved.categoryLine, "nothing is chosen, so nothing is said above the chips")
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
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()
        viewModel.until { it.categories.isNotEmpty() }

        viewModel.setCategory(food.id)
        viewModel.setLabel("Trotro")

        // The suggestion still arrives, and is shown as known, but does not take the chip.
        val settled = viewModel.until { it.suggestion != null }
        assertEquals(transport.id, settled.suggestion?.categoryId)
        assertEquals(food.id, settled.fields.categoryId)
        assertNull(settled.suggestionReason)
        assertEquals("Filed under Food & groceries", settled.categoryLine)

        // Pressing the suggested chip makes it theirs: said as filed, not as suggested.
        viewModel.setCategory(transport.id)
        assertNull(viewModel.state.value.suggestionReason)
        assertEquals("Filed under Transport", viewModel.state.value.categoryLine)
    }

    @Test
    fun `a filed row opened for changing says where it is filed, even once a suggestion arrives`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val transport = ledger.categories().first { it.name == "Transport" }
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val row = ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 500, currency = "GHS", label = "Trotro", categoryId = transport.id)
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id, editingId = row.id) }.ready()

        // The row's own filing is history the ladder finds, so a suggestion does come back.
        val settled = viewModel.until { it.categories.isNotEmpty() && it.suggestion != null }

        assertEquals(transport.id, settled.suggestion?.categoryId)
        assertNull(settled.suggestionReason)
        assertEquals("Filed under Transport", settled.categoryLine)
    }

    @Test
    fun `an account that is not there is said, and saves nothing`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { EntryViewModel(ledger, "00000000-0000-0000-0000-000000000000") }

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

        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }

        val failed = withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.accountFailure != null && it.categoryFailure != null } }
        assertEquals(
            "This account could not be read, so nothing can be added to it. Close this and try again.",
            failed.accountFailure,
        )
        assertTrue(failed.categoryFailure!!.startsWith("Categories could not be read"), failed.categoryFailure)
        assertFalse(failed.isAccountGone)
    }

    @Test
    fun `a suggestion that fails is said, and the form is left as typed`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()
        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.categories.isNotEmpty() } }
        ledger.close()

        viewModel.setAmount("5")
        viewModel.setLabel("Trotro")
        val told = withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.suggestionNotice != null } }

        assertTrue(told.suggestionNotice!!.startsWith("No category could be suggested"), told.suggestionNotice)
        assertNull(told.suggestion)
        assertEquals("Trotro", told.fields.label)
        assertEquals("5", told.fields.amount)
        assertNull(told.fields.categoryId)
    }

    @Test
    fun `an entry that fails to save keeps what was typed and says why`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()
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

    @Test
    fun `an entry left open past midnight is booked on the day it is saved`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val zone = ZoneId.of("Africa/Accra")
        val clock = MovableClock(Instant.parse("2026-11-28T23:58:00Z"), zone)
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id, clock) }.loaded()
        viewModel.setAmount("5")
        viewModel.setLabel("Kelewele")

        clock.now = Instant.parse("2026-11-29T00:03:00Z")
        viewModel.save()
        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.isSaved } }

        assertEquals("2026-11-29T00:03:00Z", ledger.transactions(account.id).single().bookedAt)
        assertEquals(LocalDate.of(2026, 11, 29), viewModel.state.value.today)
    }

    @Test
    fun `a date picked by hand stays picked across midnight`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        val zone = ZoneId.of("Africa/Accra")
        val clock = MovableClock(Instant.parse("2026-11-28T23:58:00Z"), zone)
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id, clock) }.loaded()
        viewModel.setAmount("5")
        viewModel.setLabel("Kelewele")
        viewModel.setDate(LocalDate.of(2026, 11, 28))

        clock.now = Instant.parse("2026-11-29T00:03:00Z")
        viewModel.save()
        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.isSaved } }

        // Not "now": the 28th was chosen, and it is no longer today, so it is midday there.
        assertEquals("2026-11-28T12:00:00Z", ledger.transactions(account.id).single().bookedAt)
    }

    /** A clock a test can move on, for crossing midnight without waiting for it. */
    private class MovableClock(@Volatile var now: Instant, private val zone: ZoneId) : Clock() {
        override fun instant(): Instant = now

        override fun getZone(): ZoneId = zone

        override fun withZone(zone: ZoneId): Clock = MovableClock(now, zone)
    }

    private companion object {
        const val TIMEOUT_MILLIS = 5_000L
    }

    @Test
    fun `a move writes both sides and offers only accounts in the same currency`() = runBlocking {
        val ledger = testLedger.open()
        val wallet = ledger.openAccount("MTN MoMo", AccountKind.MOMO, "GHS", 50_000)
        val bank = ledger.openAccount("GCB", AccountKind.BANK, "GHS", 0)
        ledger.openAccount("Dollar card", AccountKind.CARD, "USD", 0)
        val viewModel = viewModels.keep { EntryViewModel(ledger, wallet.id) }.loaded()

        assertEquals(listOf(bank.id), viewModel.state.value.moveTargets.map { it.id })
        viewModel.setMove()
        assertEquals(bank.id, viewModel.state.value.fields.toAccountId)
        viewModel.setAmount("200")
        viewModel.save()
        withTimeout(5_000) { viewModel.state.first { it.isSaved } }

        assertEquals(30_000, ledger.balance(wallet.id).minorUnits)
        assertEquals(20_000, ledger.balance(bank.id).minorUnits)
        val leg = ledger.transactions(bank.id).single()
        assertEquals("To GCB", leg.label)
        assertNull(leg.categoryId)
    }

    @Test
    fun `a move with no other account to go to is refused and writes nothing`() = runBlocking {
        val ledger = testLedger.open()
        val wallet = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 50_000)
        val viewModel = viewModels.keep { EntryViewModel(ledger, wallet.id) }.loaded()

        viewModel.setMove()
        viewModel.setAmount("200")
        viewModel.save()

        assertTrue(EntryField.TO_ACCOUNT in viewModel.state.value.problems)
        assertTrue(ledger.transactions(wallet.id).isEmpty())
    }

    /** Waits for the row being changed to be read into the form. */
    private suspend fun EntryViewModel.ready(): EntryViewModel = apply {
        withTimeout(TIMEOUT_MILLIS) { state.first { it.isReady } }
    }

    @Test
    fun `a row opened for changing fills the form and saves in place`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("MTN MoMo", AccountKind.MOMO, "GHS", 10_000)
        val row = ledger.record(account.id, Direction.OUT, 1_000, "GHS", "Trotro", bookedAt = Instant.now().minusSeconds(86_400 * 3))
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id, editingId = row.id) }.ready()

        val opened = viewModel.state.value
        assertTrue(opened.isEditing)
        assertEquals("10.00", opened.fields.amount)
        assertEquals("Trotro", opened.fields.label)

        viewModel.setAmount("25")
        viewModel.setLabel("Taxi")
        viewModel.save()
        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.isSaved } }

        val saved = ledger.transactions(account.id).single()
        assertEquals(row.id, saved.id)
        assertEquals(2_500, saved.amount.minorUnits)
        assertEquals("Taxi", saved.label)
        assertEquals(row.bookedAt, saved.bookedAt, "left on its day, the row keeps its moment")
    }

    @Test
    fun `a row opened for changing can be deleted`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 10_000)
        val row = ledger.record(account.id, Direction.OUT, 1_000, "GHS", "Trotro")
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id, editingId = row.id) }.ready()

        viewModel.delete()
        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.isSaved } }

        assertTrue(ledger.transactions(account.id).isEmpty())
        assertEquals(10_000, ledger.balance(account.id).minorUnits)
    }

    @Test
    fun `a row that is gone, elsewhere or not an id is not opened, and a correction says where it changes`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 10_000)
        val other = ledger.openAccount("Bank", AccountKind.BANK, "GHS", 0)
        val adjustment = ledger.reconcile(account.id, uniffi.mt_ffi.MoneyDto(9_000, "GHS")).adjustment!!
        val inOther = ledger.record(other.id, Direction.IN, 500, "GHS", "Interest")

        val correction = viewModels.keep { EntryViewModel(ledger, account.id, editingId = adjustment.id) }
        val missing = viewModels.keep { EntryViewModel(ledger, account.id, editingId = "00000000-0000-0000-0000-000000000000") }
        val wrongAccount = viewModels.keep { EntryViewModel(ledger, account.id, editingId = inOther.id) }
        val notAnId = viewModels.keep { EntryViewModel(ledger, account.id, editingId = "") }

        assertTrue(withTimeout(TIMEOUT_MILLIS) { correction.state.first { it.isRowElsewhere } }.isRowElsewhere)
        for (viewModel in listOf(missing, wrongAccount, notAnId)) {
            assertTrue(withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.isRowGone } }.isRowGone)
        }
        assertFalse(correction.state.value.isReady)
        assertNull(notAnId.state.value.accountFailure)
    }

    @Test
    fun `a row moved to another day takes that day's noon`() = runBlocking {
        val zone = ZoneId.of("Africa/Accra")
        val clock = Clock.fixed(Instant.parse("2026-12-06T09:30:00Z"), zone)
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 10_000)
        val row = ledger.record(account.id, Direction.OUT, 1_000, "GHS", "Trotro", bookedAt = Instant.parse("2026-12-04T08:15:00Z"))
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id, clock, editingId = row.id) }.ready()

        viewModel.setDate(LocalDate.of(2026, 12, 2))
        viewModel.save()
        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.isSaved } }

        assertEquals("2026-12-02T12:00:00Z", ledger.transaction(row.id).bookedAt)
    }

    @Test
    fun `a row deleted while it is open says so and keeps what was typed`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 10_000)
        val row = ledger.record(account.id, Direction.OUT, 1_000, "GHS", "Trotro")
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id, editingId = row.id) }.ready()
        ledger.deleteTransaction(row.id)

        viewModel.setLabel("Taxi")
        viewModel.save()
        val failed = withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.saveFailure != null } }

        assertEquals(ENTRY_GONE, failed.saveFailure)
        assertEquals("Taxi", failed.fields.label)
        assertFalse(failed.isSaving)
        assertFalse(failed.isSaved)

        viewModel.delete()
        assertEquals(ENTRY_GONE, withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { !it.isSaving && it.saveFailure != null } }.saveFailure)
    }

    @Test
    fun `a row changed while it is open is not overwritten, and saving again is made over it knowingly`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 10_000)
        val row = ledger.record(account.id, Direction.OUT, 1_000, "GHS", "Trotro")
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id, editingId = row.id) }.ready()
        // Meanwhile, sync or another screen changes it.
        ledger.editTransaction(row.id, Direction.OUT, 1_000, "GHS", "Bus", Instant.parse(row.bookedAt), TxStatus.CONFIRMED, null, null, "from sync", null)

        viewModel.setLabel("Taxi")
        viewModel.save()
        val failed = withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.saveFailure != null } }

        assertEquals(ENTRY_CHANGED, failed.saveFailure)
        assertEquals("Taxi", failed.fields.label, "what was typed stays")
        assertEquals("from sync", failed.editing?.note, "the screen now holds the row as it stands")
        assertEquals("Bus", ledger.transaction(row.id).label)

        viewModel.save()
        withTimeout(TIMEOUT_MILLIS) { viewModel.state.first { it.isSaved } }
        val saved = ledger.transaction(row.id)
        assertEquals("Taxi", saved.label)
        assertEquals("from sync", saved.note, "a second save keeps what the other change added")
    }

    @Test
    fun `deleting a new entry does nothing`() = runBlocking {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        ledger.record(account.id, Direction.OUT, 1_000, "GHS", "Trotro")
        val viewModel = viewModels.keep { EntryViewModel(ledger, account.id) }.loaded()

        viewModel.delete()

        assertFalse(viewModel.state.value.isSaving)
        assertEquals(1, ledger.transactions(account.id).size)
    }
}
