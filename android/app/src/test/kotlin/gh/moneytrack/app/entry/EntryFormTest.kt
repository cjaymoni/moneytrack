package gh.moneytrack.app.entry

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.TxStatus

class EntryFormTest {
    private val zone = ZoneId.of("Africa/Accra")
    private val now = Instant.parse("2026-11-28T09:15:00Z")
    private val today = LocalDate.of(2026, 11, 28)

    private fun check(amount: String, label: String = "Trotro", date: LocalDate = today, isExpected: Boolean = false) =
        checkEntry(
            EntryFields(amount = amount, label = label, date = date, isExpected = isExpected),
            currency = "GHS",
            categoryName = null,
            now = now,
            zone = zone,
        )

    private fun amountProblem(amount: String): String? =
        (check(amount) as? EntryCheck.Refused)?.problems?.get(EntryField.AMOUNT)

    @Test
    fun `a plain entry today is booked now, settled, by the amount rust read`() {
        val ready = assertIs<EntryCheck.Ready>(
            checkEntry(
                EntryFields(direction = Direction.IN, amount = " 12.5 ", label = "  Susu  ", counterparty = " ", date = today),
                currency = "GHS",
                categoryName = null,
                now = now,
                zone = zone,
            ),
        )
        assertEquals(1_250, ready.entry.minorUnits)
        assertEquals("Susu", ready.entry.label)
        assertNull(ready.entry.counterparty, "a blank counterparty is no counterparty")
        assertEquals(now, ready.entry.bookedAt)
        assertEquals(TxStatus.CONFIRMED, ready.entry.status)
        assertEquals(Direction.IN, ready.entry.direction)
    }

    @Test
    fun `an expected entry is written pending, at midday on its day`() {
        val ready = assertIs<EntryCheck.Ready>(check("1400", label = "Rent", date = today.plusDays(4), isExpected = true))
        assertEquals(TxStatus.PENDING, ready.entry.status)
        assertEquals(Instant.parse("2026-12-02T12:00:00Z"), ready.entry.bookedAt)
    }

    @Test
    fun `midday is the reader's midday, so no zone moves it onto another date`() {
        val kiritimati = ZoneId.of("Pacific/Kiritimati") // UTC+14
        val booked = bookedAt(LocalDate.of(2026, 11, 20), now, kiritimati)
        assertEquals(LocalDate.of(2026, 11, 20), booked.atZone(kiritimati).toLocalDate())
        assertEquals(Instant.parse("2026-11-19T22:00:00Z"), booked)
    }

    @Test
    fun `an empty amount and an empty label are both named`() {
        val refused = assertIs<EntryCheck.Refused>(check("   ", label = " "))
        assertEquals(setOf(EntryField.AMOUNT, EntryField.LABEL), refused.problems.keys)
        assertEquals("Enter an amount.", refused.problems[EntryField.AMOUNT])
    }

    @Test
    fun `rust's refusals arrive as something a person can fix`() {
        assertEquals("Enter the amount as digits, like 12.50 — no commas.", amountProblem("1,200"))
        assertEquals("Enter the amount as digits, like 12.50 — no commas.", amountProblem("twelve"))
        assertEquals("That has more decimal places than GHS uses.", amountProblem("1.234"))
        assertEquals("That is larger than any one entry can be.", amountProblem("99999999999999999"))
    }

    @Test
    fun `zero and negative amounts are refused, because the direction carries the sign`() {
        assertTrue(amountProblem("0")!!.startsWith("Enter an amount above zero"))
        assertTrue(amountProblem("-5")!!.startsWith("Enter an amount above zero"))
    }

    @Test
    fun `a later day makes the entry expected, and today makes it settled again`() {
        val fields = EntryFields(date = today)
        val later = fields.dated(today.plusDays(3), today)
        assertTrue(later.isExpected)
        assertFalse(later.dated(today, today).isExpected)
        assertFalse(fields.dated(today.minusDays(1), today).isExpected)
    }

    @Test
    fun `with a category and no words, the row is called by the category`() {
        val ready = assertIs<EntryCheck.Ready>(
            checkEntry(
                EntryFields(amount = "5", label = "  ", categoryId = "transport-id", date = today),
                currency = "GHS",
                categoryName = "Transport",
                now = now,
                zone = zone,
            ),
        )
        assertEquals("Transport", ready.entry.label)
        assertEquals("transport-id", ready.entry.categoryId)
    }

    @Test
    fun `words of its own win over the category's name`() {
        val ready = assertIs<EntryCheck.Ready>(
            checkEntry(
                EntryFields(amount = "5", label = "Trotro to Circle", categoryId = "transport-id", date = today),
                currency = "GHS",
                categoryName = "Transport",
                now = now,
                zone = zone,
            ),
        )
        assertEquals("Trotro to Circle", ready.entry.label)
    }

    @Test
    fun `turning the entry the other way clears a category of the wrong kind`() {
        val spending = EntryFields(direction = Direction.OUT, categoryId = "transport-id", date = today)
        assertNull(spending.directed(Direction.IN).categoryId)
        assertEquals("transport-id", spending.directed(Direction.OUT).categoryId)
    }
}
