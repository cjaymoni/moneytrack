package gh.moneytrack.app.insights

import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.ui.MINUS
import java.time.Instant
import java.time.YearMonth
import java.time.ZoneId
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.test.runTest
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.TxStatus

class InsightsTextTest {
    private val testLedger = TestLedger()
    private val zone = ZoneId.of("Africa/Accra")
    private val now = Instant.parse("2026-11-10T09:00:00Z")

    @AfterTest
    fun cleanUp() = testLedger.delete()

    @Test
    fun `a month's spending reads as one sentence naming the biggest day`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 5_000, currency = "GHS", label = "Waakye", bookedAt = Instant.parse("2026-11-03T09:00:00Z"))
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 1_000, currency = "GHS", label = "Fare", bookedAt = Instant.parse("2026-11-05T09:00:00Z"))

        val daily = ledger.daily(YearMonth.of(2026, 11), zone).single()

        assertEquals("60.00 GHS in all, on 2 days. The most was 50.00 on Tuesday 3 November.", dailySummary(daily))
    }

    @Test
    fun `a month with nothing spent has no sentence`() = runTest {
        val ledger = testLedger.open()
        ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)

        assertNull(dailySummary(ledger.daily(YearMonth.of(2026, 11), zone).single()))
        assertTrue(isQuiet(ledger.trend(YearMonth.of(2026, 11), 6, zone).single()))
    }

    @Test
    fun `a forecast that runs short names the day, the row and the balance`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 15_000, currency = "GHS", label = "Rent", bookedAt = Instant.parse("2026-11-20T09:00:00Z"), status = TxStatus.PENDING)

        val outlook = ledger.outlook(now, 30).single()
        val said = verdict(outlook, 30, zone)

        assertTrue(said.isWarning)
        assertEquals("Goes below zero on Friday 20 November 2026: Rent takes it to ${MINUS}50.00 GHS.", said.text)
        assertEquals("Lowest point coming up", lowPointLabel(outlook))
        assertEquals("On 20 NOV, after Rent · balance now 100.00", lowPointDetail(outlook, zone))
        assertEquals("now 100.00 GHS, lowest ${MINUS}50.00 GHS on 20 NOV", balanceAheadLine(outlook, zone))
    }

    @Test
    fun `a forecast already below zero says so and suggests why`() = runTest {
        val ledger = testLedger.open()
        ledger.openAccount("Card", AccountKind.CARD, "GHS", -2_000)

        val outlook = ledger.outlook(now, 30).single()
        val said = verdict(outlook, 30, zone)

        assertTrue(said.isWarning)
        assertTrue(said.text.startsWith("Below zero now: ${MINUS}20.00 GHS."), said.text)
        assertEquals("Lowest point is today", lowPointLabel(outlook))
        assertEquals("Balance now ${MINUS}20.00", lowPointDetail(outlook, zone))
        assertEquals("now ${MINUS}20.00 GHS, lowest ${MINUS}20.00 GHS today", balanceAheadLine(outlook, zone))
    }

    @Test
    fun `a forecast that holds up says it stays above zero`() = runTest {
        val ledger = testLedger.open()
        ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)

        val said = verdict(ledger.outlook(now, 90).single(), 90, zone)

        assertFalse(said.isWarning)
        assertEquals("Stays above zero for the next 90 days.", said.text)
    }

    @Test
    fun `a picked month's figures read in words`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.record(accountId = account.id, direction = Direction.IN, minorUnits = 400_000, currency = "GHS", label = "Salary", bookedAt = Instant.parse("2026-11-01T09:00:00Z"))
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 150_000, currency = "GHS", label = "Rent", bookedAt = Instant.parse("2026-11-02T09:00:00Z"))

        val november = ledger.trend(YearMonth.of(2026, 11), 6, zone).single().months.last()

        assertEquals("November 2026: 4,000.00 GHS in, 1,500.00 GHS out, 2,500.00 GHS difference.", monthFigures(november, "GHS"))
        assertEquals("November 2026: money in 4,000.00 GHS, money out 1,500.00 GHS", monthSpoken(november, "GHS"))
    }
}
