package gh.moneytrack.app.ui

import java.time.Instant
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import uniffi.mt_ffi.MoneyDto

class ChartFormatTest {
    @Test
    fun `a gridline drops the pennies only when there are none`() {
        assertEquals("2,000", tickLabel(MoneyDto(200_000, "GHS")))
        assertEquals("0", tickLabel(MoneyDto(0, "GHS")))
        assertEquals("12.50", tickLabel(MoneyDto(1_250, "GHS")))
        // The CFA franc has no minor unit, so there is nothing to drop.
        assertEquals("5,000", tickLabel(MoneyDto(5_000, "XOF")))
    }

    @Test
    fun `a month carries its year first and in January`() {
        assertEquals("Nov 2026", axisMonth(YearMonth.of(2026, 11), isFirst = true))
        assertEquals("Dec", axisMonth(YearMonth.of(2026, 12), isFirst = false))
        assertEquals("Jan 2027", axisMonth(YearMonth.of(2027, 1), isFirst = false))
    }

    @Test
    fun `only some days are labelled`() {
        assertEquals("1", axisDay(LocalDate.of(2026, 11, 1)))
        assertEquals("", axisDay(LocalDate.of(2026, 11, 2)))
        assertEquals("30", axisDay(LocalDate.of(2026, 11, 30)))
        assertEquals("", axisDay(LocalDate.of(2026, 10, 31)))
    }

    @Test
    fun `days, months and dates read as words`() {
        assertEquals("Tuesday 3 November", dayName(LocalDate.of(2026, 11, 3)))
        assertEquals("November 2026", monthName(YearMonth.of(2026, 11)))
        assertEquals("3 Nov", shortDate(Instant.parse("2026-11-03T09:00:00Z"), ZoneId.of("Africa/Accra")))
    }
}
