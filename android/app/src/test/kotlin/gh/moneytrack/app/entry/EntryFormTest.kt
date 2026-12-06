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

    private val transport = uniffi.mt_ffi.CategoryDto(
        id = "transport-id",
        name = "Transport",
        parentId = null,
        kind = uniffi.mt_ffi.CategoryKind.EXPENSE,
        icon = null,
        isSystem = false,
        sortOrder = 2,
        sync = uniffi.mt_ffi.SyncMetaDto("2026-11-28T09:00:00Z", "2026-11-28T09:00:00Z", null, "00000000-0000-0000-0000-000000000001"),
    )
    private val byId = mapOf(transport.id to transport)

    private fun verdict(categoryId: String?, basis: uniffi.mt_ffi.VerdictBasis, skipped: List<String> = emptyList()) =
        uniffi.mt_ffi.CategorisationDto(
            categoryId = categoryId,
            basis = basis,
            sourceId = null,
            confidenceBps = 9_000u,
            skippedRules = skipped,
        )

    @Test
    fun `a verdict from history or a rule says where it came from`() {
        assertEquals(
            CategorySuggestion("transport-id", "Transport, as you filed it last time."),
            suggestionFrom(verdict("transport-id", uniffi.mt_ffi.VerdictBasis.HISTORY), byId),
        )
        assertEquals(
            "Transport, from a rule you set.",
            suggestionFrom(verdict("transport-id", uniffi.mt_ffi.VerdictBasis.RULE), byId)?.reason,
        )
    }

    @Test
    fun `nothing is suggested for no match, or for a category this screen does not have`() {
        assertNull(suggestionFrom(verdict(null, uniffi.mt_ffi.VerdictBasis.UNMATCHED), byId))
        assertNull(suggestionFrom(verdict("deleted-id", uniffi.mt_ffi.VerdictBasis.HISTORY), byId))
    }

    @Test
    fun `skipped rules are counted out loud`() {
        val history = uniffi.mt_ffi.VerdictBasis.HISTORY
        assertNull(skippedRulesNotice(verdict(null, history)))
        assertEquals("One saved rule could not be read, so suggestions skip it.", skippedRulesNotice(verdict(null, history, listOf("a"))))
        assertEquals("2 saved rules could not be read, so suggestions skip them.", skippedRulesNotice(verdict(null, history, listOf("a", "b"))))
    }

    @Test
    fun `a suggestion fills the category until the person chooses one`() {
        val suggestion = CategorySuggestion("transport-id", "Transport, as you filed it last time.")
        val fields = EntryFields(date = today)

        assertEquals("transport-id", fields.suggested(suggestion).categoryId)
        assertNull(fields.suggested(suggestion).suggested(null).categoryId, "a suggestion of nothing kept a suggested category")

        val chosen = fields.filedByHand("food-id")
        assertEquals("food-id", chosen.suggested(suggestion).categoryId)
        val clearedByHand = fields.filedByHand(null)
        assertNull(clearedByHand.suggested(suggestion).categoryId, "a suggestion overrode a category the person cleared")
    }

    @Test
    fun `turning the entry the other way lets suggestions choose again`() {
        val chosen = EntryFields(direction = Direction.OUT, date = today).filedByHand("food-id")
        val turned = chosen.directed(Direction.IN)
        assertFalse(turned.isCategoryByHand)
        assertNull(turned.categoryId)
    }

    @Test
    fun `there is nothing to ask about until something is typed`() {
        assertNull(EntryFields(label = "  ", counterparty = " ", date = today).suggestionQuery)
        assertEquals(
            SuggestionQuery("Trotro", null, Direction.OUT),
            EntryFields(label = " Trotro ", date = today).suggestionQuery,
        )
        assertEquals(
            SuggestionQuery("", "MTN", Direction.IN),
            EntryFields(direction = Direction.IN, counterparty = "MTN", date = today).suggestionQuery,
        )
    }

    @Test
    fun `an untouched date follows the calendar, and a picked one stays`() {
        val yesterday = today.minusDays(1)
        val untouched = EntryFields(date = yesterday)
        assertEquals(today, untouched.asOf(today).date)

        val picked = EntryFields(date = today).dated(yesterday, today)
        assertTrue(picked.isDateByHand)
        assertEquals(yesterday, picked.asOf(today.plusDays(1)).date)
    }

    @Test
    fun `a move goes to the account picked, labelled with it, and takes no category`() {
        val fields = EntryFields(amount = "200", counterparty = "Kofi", categoryId = "food", date = today).moving(fallbackTo = "bank")

        val ready = assertIs<EntryCheck.Ready>(checkEntry(fields, "GHS", null, now, zone, toAccountName = "GCB current"))

        assertEquals("bank", ready.entry.toAccountId)
        assertEquals("To GCB current", ready.entry.label)
        assertNull(ready.entry.categoryId)
        assertNull(ready.entry.counterparty)
        assertEquals(20_000, ready.entry.minorUnits)
    }

    @Test
    fun `a move with nowhere to go is refused on that field`() {
        val fields = EntryFields(amount = "200", date = today).moving(fallbackTo = null)

        val refused = assertIs<EntryCheck.Refused>(checkEntry(fields, "GHS", null, now, zone))

        assertEquals(setOf(EntryField.TO_ACCOUNT), refused.problems.keys)
    }

    @Test
    fun `leaving move for out or in drops the move but remembers where it was going`() {
        val moving = EntryFields(date = today).moving(fallbackTo = "bank").copy(toAccountId = "cash")

        val out = moving.directed(Direction.OUT)

        assertFalse(out.isMove)
        assertEquals("cash", out.moving(fallbackTo = "bank").toAccountId)
        assertNull(moving.suggestionQuery, "a move is never filed, so nothing is suggested")
        assertTrue(moving.directed(Direction.IN).direction == Direction.IN)
    }
}
