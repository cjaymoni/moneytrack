package gh.moneytrack.core

import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue

class ZoneTablesTest {
    @Test
    fun `a fixed offset crosses as its one offset, claiming every instant`() {
        val table = zoneTable(ZoneOffset.ofHours(1), LocalDate.of(2026, 1, 1), LocalDate.of(2026, 12, 31))

        assertEquals(3_600, table.baseOffsetSeconds)
        assertTrue(table.transitions.isEmpty())
        assertNull(table.coversFrom)
        assertNull(table.coversThrough)
    }

    @Test
    fun `a named zone with no change in the window still claims only the window`() {
        // Lagos has not shifted in decades, but its rules hold history, so the table says
        // which window it vouches for rather than claiming all time.
        val table = zoneTable(ZoneId.of("Africa/Lagos"), LocalDate.of(2026, 1, 1), LocalDate.of(2026, 1, 31))

        assertEquals(3_600, table.baseOffsetSeconds)
        assertTrue(table.transitions.isEmpty())
        assertEquals("2025-12-30T00:00:00Z", table.coversFrom)
        assertEquals("2026-02-03T00:00:00Z", table.coversThrough)
    }

    @Test
    fun `a zone that shifts carries each change in the window and claims the window`() {
        val table = zoneTable(ZoneId.of("Europe/London"), LocalDate.of(2026, 3, 1), LocalDate.of(2026, 10, 31))

        assertEquals(0, table.baseOffsetSeconds)
        // Into summer time on the last Sunday of March, out of it on the last of October.
        assertEquals(listOf("2026-03-29T01:00:00Z" to 3_600, "2026-10-25T01:00:00Z" to 0), table.transitions.map { it.at to it.offsetSeconds })
        assertEquals("2026-02-27T00:00:00Z", table.coversFrom)
        assertEquals("2026-11-03T00:00:00Z", table.coversThrough)
    }

    @Test
    fun `a window that ends before it starts is refused`() {
        assertFailsWith<IllegalArgumentException> {
            zoneTable(ZoneId.of("Africa/Accra"), LocalDate.of(2026, 2, 1), LocalDate.of(2026, 1, 31))
        }
    }
}
