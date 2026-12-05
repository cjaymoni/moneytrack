package gh.moneytrack.app.reports

import java.time.LocalDate
import java.time.YearMonth
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class ReportChoiceTest {
    private val today = LocalDate.of(2026, 12, 5)

    private fun month(year: Int, month: Int, format: ReportFormat = ReportFormat.PDF) =
        ReportChoice(PeriodKind.MONTH, YearMonth.of(year, month), format)

    @Test
    fun `a month covers its first to its last day, a leap February included`() {
        val february = month(2028, 2).period
        assertEquals(LocalDate.of(2028, 2, 1), february.firstDay)
        assertEquals(LocalDate.of(2028, 2, 29), february.lastDay)
        assertEquals("February 2028", february.title)
        assertEquals("moneytrack-report-2028-02.pdf", month(2028, 2).fileName)
    }

    @Test
    fun `a year covers the first of January to the last of December`() {
        val year = month(2026, 11, ReportFormat.CSV).copy(kind = PeriodKind.YEAR)
        assertEquals(LocalDate.of(2026, 1, 1), year.period.firstDay)
        assertEquals(LocalDate.of(2026, 12, 31), year.period.lastDay)
        assertEquals("2026", year.period.title)
        assertEquals("moneytrack-report-2026.csv", year.fileName)
    }

    @Test
    fun `later stops at the month that today is in`() {
        val november = month(2026, 11)
        assertTrue(november.canGoLater(today))
        val december = november.later(today)
        assertEquals(YearMonth.of(2026, 12), december.month)
        assertFalse(december.canGoLater(today))
        assertEquals(december, december.later(today))
    }

    @Test
    fun `a year step onto this year keeps the month no later than this one`() {
        val lastYear = ReportChoice(PeriodKind.YEAR, YearMonth.of(2025, 12), ReportFormat.PDF)
        assertTrue(lastYear.canGoLater(today))
        val thisYear = lastYear.later(today)
        // December 2026 has started, so it is kept; had it been next year's, it would not be.
        assertEquals(YearMonth.of(2026, 12), thisYear.month)
        assertFalse(thisYear.canGoLater(today))

        val inMarch = LocalDate.of(2026, 3, 10)
        val fromLastAutumn = ReportChoice(PeriodKind.YEAR, YearMonth.of(2025, 10), ReportFormat.PDF)
        assertEquals(YearMonth.of(2026, 3), fromLastAutumn.later(inMarch).month)
    }

    @Test
    fun `earlier stops at the earliest year`() {
        val first = month(EARLIEST_REPORT_YEAR, 1)
        assertFalse(first.canGoEarlier())
        assertEquals(first, first.earlier())
        assertEquals(YearMonth.of(EARLIEST_REPORT_YEAR, 1), month(EARLIEST_REPORT_YEAR, 2).earlier().month)

        val firstYear = ReportChoice(PeriodKind.YEAR, YearMonth.of(EARLIEST_REPORT_YEAR, 6), ReportFormat.PDF)
        assertFalse(firstYear.canGoEarlier())
        assertEquals(EARLIEST_REPORT_YEAR, ReportChoice(PeriodKind.YEAR, YearMonth.of(EARLIEST_REPORT_YEAR + 1, 6), ReportFormat.PDF).earlier().month.year)
    }

    @Test
    fun `a starting month that has not started, or is too early, is brought within range`() {
        assertEquals(YearMonth.of(2026, 12), ReportChoice.startingAt(YearMonth.of(2027, 4), today).month)
        assertEquals(YearMonth.of(EARLIEST_REPORT_YEAR, 1), ReportChoice.startingAt(YearMonth.of(1990, 4), today).month)
        assertEquals(YearMonth.of(2026, 6), ReportChoice.startingAt(YearMonth.of(2026, 6), today).month)
        assertEquals(PeriodKind.MONTH, ReportChoice.startingAt(YearMonth.of(2026, 6), today).kind)
    }

    @Test
    fun `only a started month from the earliest year on is offered`() {
        assertTrue(month(2026, 12).isOffered(today))
        assertFalse(month(2027, 1).isOffered(today))
        assertFalse(month(EARLIEST_REPORT_YEAR - 1, 12).isOffered(today))
        assertTrue(month(EARLIEST_REPORT_YEAR, 1).isOffered(today))
    }
}
