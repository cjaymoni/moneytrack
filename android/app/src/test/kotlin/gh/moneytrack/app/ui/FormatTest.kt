package gh.moneytrack.app.ui

import java.time.Instant
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.MoneyDto

class FormatTest {
    private fun cedis(minor: Long) = MoneyDto(minorUnits = minor, currency = "GHS")

    @Test
    fun `thousands are grouped and the minus is the real one`() {
        assertEquals("12,500.00", grouped("12500.00"))
        assertEquals("${MINUS}1,234,567.89", grouped("-1234567.89"))
        assertEquals("999.99", grouped("999.99"))
        assertEquals("0.05", grouped("0.05"))
    }

    @Test
    fun `a currency with no minor unit groups too`() {
        assertEquals("1,500", grouped("1500"))
    }

    @Test
    fun `text that is not a rendered amount comes back untouched`() {
        assertEquals("—", grouped("—"))
        assertEquals("12.5.0", grouped("12.5.0"))
        assertEquals("", grouped(""))
    }

    @Test
    fun `a row's sign comes from its direction, not from negating`() {
        assertEquals("+4,200.00", signedText(cedis(420_000), Direction.IN))
        assertEquals("${MINUS}5.00", signedText(cedis(500), Direction.OUT))
    }

    @Test
    fun `a balance carries its own sign and grouping, formatted in rust`() {
        assertEquals("${MINUS}1,400.00", balanceText(cedis(-140_000)))
        assertEquals("0.00", balanceText(cedis(0)))
    }

    @Test
    fun `the gutter date is read on the reader's own clock`() {
        // 23:30 UTC on the 9th is already the 10th in a zone ahead of UTC.
        val lateEvening = Instant.parse("2026-11-09T23:30:00Z")
        assertEquals("09 NOV", gutterDate(lateEvening, ZoneId.of("Africa/Accra")))
        assertEquals("10 NOV", gutterDate(lateEvening, ZoneId.of("Africa/Lagos")))
        assertEquals("Monday 9 November 2026", longDate(lateEvening, ZoneId.of("Africa/Accra")))
        assertEquals("9 November", dayMonth(lateEvening, ZoneId.of("Africa/Accra")))
    }
}
