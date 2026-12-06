package gh.moneytrack.app.ledger

import gh.moneytrack.app.ui.ThreadMark
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import uniffi.mt_ffi.Direction

class LedgerLinesTest {
    private fun row(id: String, day: String, mark: RowMark? = RowMark.BY_HAND, isPlanned: Boolean = false) = LedgerRow(
        id = id,
        gutter = day,
        spokenDate = "spoken $day",
        label = "Row $id",
        counterparty = null,
        category = null,
        categoryId = null,
        direction = Direction.OUT,
        amount = "−1.00",
        isIncome = false,
        balanceAfter = "9.00",
        isShort = false,
        isPlanned = isPlanned,
        mark = if (isPlanned) null else mark,
    )

    private fun view(past: List<LedgerRow>, ahead: List<LedgerRow> = emptyList(), beyond: Int = 0) = LedgerView(
        accountName = "Wallet",
        currency = "GHS",
        balance = "10.00",
        balancePlain = "10.00",
        opening = "0.00",
        asOf = "6 December",
        past = past,
        ahead = ahead,
        beyond = beyond,
    )

    @Test
    fun `each day gets one head, and the today rule sits between history and plan`() {
        val lines = ledgerLines(
            view(
                past = listOf(row("a", "04 Dec"), row("b", "04 Dec"), row("c", "05 Dec")),
                ahead = listOf(row("d", "09 Dec", isPlanned = true)),
                beyond = 2,
            ),
        )
        assertEquals(
            listOf("opening", "day:past:04 Dec", "a", "b", "day:past:05 Dec", "c", "today", "day:ahead:09 Dec", "d", "beyond"),
            lines.map { it.key },
        )
        assertEquals(LedgerLine.Beyond(2), lines.last())
    }

    @Test
    fun `a day split by the today rule keeps unique keys on both sides`() {
        val lines = ledgerLines(view(past = listOf(row("a", "06 Dec")), ahead = listOf(row("b", "06 Dec", isPlanned = true))))
        val keys = lines.map { it.key }
        assertEquals(keys.size, keys.toSet().size)
    }

    @Test
    fun `an empty ledger is the opening line and the today rule`() {
        assertEquals(listOf(LedgerLine.Opening, LedgerLine.Today), ledgerLines(view(past = emptyList())))
    }

    @Test
    fun `checked and imported rows wear gold, by-hand ones ink, planned ones dots`() {
        assertEquals(ThreadMark.CHECKED, threadFor(row("a", "d", RowMark.CHECKED)))
        assertEquals(ThreadMark.CHECKED, threadFor(row("a", "d", RowMark.IMPORTED)))
        assertEquals(ThreadMark.BY_HAND, threadFor(row("a", "d", RowMark.BY_HAND)))
        assertEquals(ThreadMark.BY_HAND, threadFor(row("a", "d", RowMark.ADJUSTMENT)))
        assertEquals(ThreadMark.BY_HAND, threadFor(row("a", "d", RowMark.CONFIRMED)))
        assertEquals(ThreadMark.PLANNED, threadFor(row("a", "d", isPlanned = true)))
        assertEquals(ThreadMark.NONE, threadFor(row("a", "d", mark = null)))
    }

    @Test
    fun `nothing weaves the first time an account is shown`() {
        assertTrue(newlyChecked(null, view(past = listOf(row("a", "d", RowMark.CHECKED)))).isEmpty())
    }

    @Test
    fun `only rows checked since the last look weave`() {
        val now = view(past = listOf(row("a", "d", RowMark.CHECKED), row("b", "d", RowMark.CHECKED), row("c", "d", RowMark.BY_HAND)))
        assertEquals(setOf("b"), newlyChecked(seen = setOf("a"), view = now))
        assertEquals(setOf("a", "b"), checkedIds(now))
    }
}
