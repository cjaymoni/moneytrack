package gh.moneytrack.app.entry

import gh.moneytrack.app.ui.TypedAmount
import gh.moneytrack.app.ui.typedAmount
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.StoreException
import uniffi.mt_ffi.SyncMetaDto
import uniffi.mt_ffi.TransactionDto
import uniffi.mt_ffi.TxSource
import uniffi.mt_ffi.TxStatus

/** Changing a row: how it fills the entry form, and when it is booked once changed. */
class EditingTest {
    private val accra = ZoneId.of("Africa/Accra")

    private fun row(
        minor: Long = 150_050,
        status: TxStatus = TxStatus.CONFIRMED,
        counterparty: String? = "Auntie Muni",
        categoryId: String? = "salary",
        bookedAt: String = "2026-12-04T23:30:00Z",
    ) = TransactionDto(
        id = "row", accountId = "momo", direction = Direction.IN, amount = MoneyDto(minor, "GHS"), bookedAt = bookedAt,
        categoryId = categoryId, label = "Pay", counterparty = counterparty, note = null, status = status,
        source = TxSource.MANUAL, sourceRef = null, externalId = null, recurringId = null, transferId = null, counted = null,
        sync = SyncMetaDto("2026-12-01T00:00:00Z", "2026-12-01T00:00:00Z", null, "d"),
    )

    @Test
    fun `a row fills the form and its amount reads back the same`() {
        val fields = entryFields(row(), accra)

        assertEquals(Direction.IN, fields.direction)
        assertEquals("Pay", fields.label)
        assertEquals("Auntie Muni", fields.counterparty)
        assertEquals("salary", fields.categoryId)
        assertTrue(fields.isCategoryByHand, "a filed row keeps its category against suggestions")
        assertTrue(fields.isDateByHand, "the row's day stays its day, not today")
        assertFalse(fields.isExpected)
        assertEquals(TypedAmount.Read(150_050), typedAmount(fields.amount, "GHS"))
    }

    @Test
    fun `the day is read on the reader's calendar`() {
        // 23:30 UTC on the 4th is the 5th in Auckland and still the 4th in Accra.
        assertEquals(LocalDate.of(2026, 12, 4), entryFields(row(), accra).date)
        assertEquals(LocalDate.of(2026, 12, 5), entryFields(row(), ZoneId.of("Pacific/Auckland")).date)
    }

    @Test
    fun `a planned unfiled row stays expected and may still take a suggestion`() {
        val fields = entryFields(row(minor = 5, status = TxStatus.PENDING, counterparty = null, categoryId = null), accra)

        assertTrue(fields.isExpected)
        assertEquals("", fields.counterparty)
        assertFalse(fields.isCategoryByHand)
        assertEquals(TypedAmount.Read(5), typedAmount(fields.amount, "GHS"))
    }

    @Test
    fun `a row left on its day keeps its moment and a moved one takes the new day's`() {
        val original = Instant.parse("2026-12-04T08:15:00Z")
        val sameDay = Instant.parse("2026-12-04T12:00:00Z")
        val nextDay = Instant.parse("2026-12-05T12:00:00Z")

        assertEquals(original, editedMoment(original, sameDay, accra))
        assertEquals(nextDay, editedMoment(original, nextDay, accra))
    }

    @Test
    fun `the delete confirmation names the row and says what happens`() {
        assertEquals(
            "Trotro, −5.00. It comes out of the ledger and the balance changes to match.",
            deleteDetail("Trotro", "−5.00", isPlanned = false),
        )
        assertTrue("outlook" in deleteDetail("Rent", "−1,500.00", isPlanned = true))
    }

    @Test
    fun `a gone row says so, a refusal says its reason, and anything else the sentence`() {
        assertEquals(ENTRY_GONE, entryRefusal(StoreException.NotFound("transaction", "row"), "Try again.", "test"))
        assertEquals(
            ENTRY_CHANGED,
            entryRefusal(StoreException.Conflict("transaction", "this entry changed since you opened it"), "Try again.", "test"),
        )
        assertEquals(
            "The amount is in USD and the account holds GHS.",
            entryRefusal(StoreException.Invalid("transaction", "the amount is in USD and the account holds GHS"), "Try again.", "test"),
        )
        assertEquals("Try again.", entryRefusal(StoreException.Closed(), "Try again.", "test"))
    }
}
