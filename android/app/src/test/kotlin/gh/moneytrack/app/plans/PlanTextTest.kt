package gh.moneytrack.app.plans

import gh.moneytrack.app.ui.MINUS
import java.time.LocalDate
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import uniffi.mt_ffi.BudgetLevel
import uniffi.mt_ffi.BudgetStatusDto
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.RecurrenceFreq

class PlanTextTest {
    private val today = LocalDate.of(2026, 11, 20)

    private fun status(spent: Long, remaining: Long, usedBps: Int, level: BudgetLevel, endsOn: String = "2026-11-30") =
        BudgetStatusDto(
            budgetId = "b",
            periodStartsOn = "2026-11-01",
            periodEndsOn = endsOn,
            cap = MoneyDto(100_000, "GHS"),
            spent = MoneyDto(spent, "GHS"),
            remaining = MoneyDto(remaining, "GHS"),
            usedBps = usedBps.toUShort(),
            level = level,
        )

    @Test
    fun `a cadence reads as the web says it`() {
        val friday = LocalDate.of(2026, 11, 20)
        assertEquals("Every day", cadence(RecurrenceFreq.DAILY, 1, friday))
        assertEquals("Every 3 days", cadence(RecurrenceFreq.DAILY, 3, friday))
        assertEquals("Every 2 weeks on Friday", cadence(RecurrenceFreq.WEEKLY, 2, friday))
        assertEquals("Every month on the 1st", cadence(RecurrenceFreq.MONTHLY, 1, LocalDate.of(2026, 12, 1)))
        assertEquals(
            "Every 6 months on the 31st, or the last day of a shorter month",
            cadence(RecurrenceFreq.MONTHLY, 6, LocalDate.of(2026, 12, 31)),
        )
        assertEquals("Every year on 5 March", cadence(RecurrenceFreq.YEARLY, 1, LocalDate.of(2027, 3, 5)))
    }

    @Test
    fun `ordinals take th in the teens`() {
        assertEquals(listOf("1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd", "31st"),
            listOf(1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 31).map(::ordinal))
    }

    @Test
    fun `the meter fills whole tenths, then counts past the limit with a half cell`() {
        assertEquals(Meter(filled = 8, past = 0, hasHalf = false), meter(8_500))
        assertEquals(Meter(filled = 10, past = 0, hasHalf = false), meter(10_000))
        assertEquals(Meter(filled = 10, past = 2, hasHalf = true), meter(12_500))
        assertEquals(Meter(filled = 10, past = 10, hasHalf = false), meter(65_535))
    }

    @Test
    fun `a budget under its limit says what is left and for how long`() {
        val foot = budgetFoot(status(40_000, 60_000, 4_000, BudgetLevel.UNDER), today)
        assertEquals("600.00 left, 11 days to go", foot.left)
        assertEquals("40% of the limit used", foot.right)
        assertFalse(foot.isOver)
    }

    @Test
    fun `the last day of a period reads naturally`() {
        val foot = budgetFoot(status(85_000, 15_000, 8_500, BudgetLevel.WARNING, endsOn = "2026-11-20"), today)
        assertEquals("150.00 left, last day today", foot.left)
        assertEquals("85% of the limit used · close to the limit", foot.right)
    }

    @Test
    fun `a budget at or past its limit says so`() {
        val reached = budgetFoot(status(100_000, 0, 10_000, BudgetLevel.OVER), today)
        assertEquals("Limit reached", reached.left)
        assertTrue(reached.isOver)

        val past = budgetFoot(status(125_000, -25_000, 12_500, BudgetLevel.OVER), today)
        assertEquals("Over by 250.00", past.left)
        assertFalse(past.left.contains(MINUS))
        assertEquals("far past", usedLabel(65_535))
    }

    @Test
    fun `the series summary says when it runs, and what happens to dates gone`() {
        val words = { day: LocalDate -> day.toString() }
        assertEquals(
            "Every month on the 1st, from 2026-12-01 until 2027-06-01.",
            seriesSummary(RecurrenceFreq.MONTHLY, 1, LocalDate.of(2026, 12, 1), LocalDate.of(2027, 6, 1), today, words),
        )
        assertEquals(
            "Every month on the 1st, from 2026-11-01. Dates already past are added as planned, for you to mark as paid.",
            seriesSummary(RecurrenceFreq.MONTHLY, 1, LocalDate.of(2026, 11, 1), null, today, words),
        )
        assertEquals("Never", warnLabel(0))
        assertEquals("At 80%", warnLabel(8_000))
    }
}
