package gh.moneytrack.app.ledger

import gh.moneytrack.app.TestLedger
import gh.moneytrack.core.Ledger
import gh.moneytrack.app.ui.MINUS
import java.time.Duration
import java.time.Instant
import java.time.ZoneId
import java.time.temporal.ChronoUnit
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.test.runTest
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.BalanceBasis
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.TxSource
import uniffi.mt_ffi.TxStatus

class LedgerViewTest {
    private val testLedger = TestLedger()
    private val zone = ZoneId.of("Africa/Accra")
    private val now = Instant.now()

    @AfterTest
    fun cleanUp() = testLedger.delete()

    @Test
    fun `history runs through today into the forecast, and later rows are only counted`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("MTN MoMo", AccountKind.MOMO, "GHS", 100_000)
        suspend fun record(label: String, offset: Duration, direction: Direction, minor: Long, status: TxStatus) =
            ledger.record(
                accountId = account.id,
                direction = direction,
                minorUnits = minor,
                currency = "GHS",
                label = label,
                bookedAt = now.plus(offset),
                status = status,
            )
        record("Trotro", Duration.ofDays(-2), Direction.OUT, 500, TxStatus.CONFIRMED)
        record("Rent", Duration.ofDays(10), Direction.OUT, 140_000, TxStatus.PENDING)
        record("Salary", Duration.ofDays(30), Direction.IN, 420_000, TxStatus.PENDING)
        record("Next year's dues", Duration.ofDays(200), Direction.OUT, 1_000, TxStatus.PENDING)

        val view = ledgerView(
            account,
            ledger.walk(account),
            ledger.balance(account.id, BalanceBasis.CONFIRMED),
            emptyList(),
            now,
            zone,
        )

        assertEquals(listOf("Trotro"), view.past.map { it.label })
        assertEquals(listOf("Rent", "Salary"), view.ahead.map { it.label })
        assertEquals(1, view.beyond)
        assertEquals("995.00", view.balance)
        assertEquals("1,000.00", view.opening)

        val trotro = view.past.single()
        assertEquals("${MINUS}5.00", trotro.amount)
        assertEquals("995.00", trotro.balanceAfter)
        assertEquals(RowMark.BY_HAND, trotro.mark)

        val (rent, salary) = view.ahead
        // The rent runs the account short; the salary brings it back.
        assertEquals("${MINUS}405.00", rent.balanceAfter)
        assertTrue(rent.isShort)
        assertTrue(rent.isPlanned)
        assertNull(rent.mark, "a planned row has not been settled, so it carries no mark")
        assertEquals("+4,200.00", salary.amount)
        assertTrue(salary.isIncome)
    }

    @Test
    fun `a pending row already due stays above the today rule`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 1_000,
            currency = "GHS",
            label = "Water bill",
            bookedAt = now.minus(Duration.ofDays(1)),
            status = TxStatus.PENDING,
        )

        val view = ledgerView(account, ledger.walk(account), ledger.balance(account.id, BalanceBasis.CONFIRMED), emptyList(), now, zone)

        assertEquals(listOf("Water bill"), view.past.map { it.label })
        assertTrue(view.past.single().isPlanned)
    }

    @Test
    fun `every settled source says how it got there`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("GCB", AccountKind.BANK, "GHS", 0)
        val sources = listOf(TxSource.MANUAL, TxSource.CSV, TxSource.SMS, TxSource.RECURRING)
        sources.forEachIndexed { index, source ->
            ledger.record(
                accountId = account.id,
                direction = Direction.IN,
                minorUnits = 100,
                currency = "GHS",
                label = source.name,
                bookedAt = now.minus(Duration.ofHours(10L - index)),
                source = source,
            )
        }

        val view = ledgerView(account, ledger.walk(account), ledger.balance(account.id, BalanceBasis.CONFIRMED), emptyList(), now, zone)

        assertEquals(
            listOf(RowMark.BY_HAND, RowMark.IMPORTED, RowMark.CHECKED, RowMark.CONFIRMED),
            view.past.map { it.mark },
        )
    }

    @Test
    fun `an empty account says so`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 2_000)

        val view = ledgerView(account, ledger.walk(account), ledger.balance(account.id, BalanceBasis.CONFIRMED), emptyList(), now, zone)

        assertTrue(view.isEmpty)
        assertEquals("20.00", view.balance)
    }

    @Test
    fun `a walk that does not cover its rows is refused rather than shown`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 100,
            currency = "GHS",
            label = "Pure water",
            bookedAt = now.minusSeconds(60),
        )
        val walked = ledger.walk(account)
        val mismatched = walked.copy(walk = walked.walk.copy(entries = emptyList()))

        val failure = assertFailsWith<IllegalStateException> {
            ledgerView(account, mismatched, ledger.balance(account.id, BalanceBasis.CONFIRMED), emptyList(), now, zone)
        }
        assertTrue(failure.message!!.contains(walked.rows.single().id))
    }

    @Test
    fun `a row names its category, and an unfiled one names none`() = runTest {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val categories = ledger.categories()
        val transport = categories.first { it.name == "Transport" }
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        suspend fun spend(label: String, categoryId: String?) = ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 100,
            currency = "GHS",
            label = label,
            bookedAt = now.minusSeconds(60),
            categoryId = categoryId,
        )
        spend("Trotro", transport.id)
        spend("Gift", null)

        val view = ledgerView(account, ledger.walk(account), ledger.balance(account.id, BalanceBasis.CONFIRMED), categories, now, zone)

        val (trotro, gift) = view.past
        assertEquals("Transport", trotro.category)
        assertEquals(transport.id, trotro.categoryId)
        assertEquals(Direction.OUT, trotro.direction)
        assertNull(gift.category)
        assertNull(gift.categoryId)
    }

    @Test
    fun `a row filed under a category that is no longer listed reads as filed nowhere`() = runTest {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val categories = ledger.categories()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 100,
            currency = "GHS",
            label = "Trotro",
            bookedAt = now.minusSeconds(60),
            categoryId = categories.first().id,
        )

        val withoutIt = categories.drop(1)
        val row = ledgerView(account, ledger.walk(account), ledger.balance(account.id, BalanceBasis.CONFIRMED), withoutIt, now, zone)
            .past.single()

        assertNull(row.category)
        assertNull(row.categoryId)
    }

    @Test
    fun `a row exactly now is past, and one exactly at the window's end is still ahead`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        // The store keeps whole milliseconds, so the edges are set on a whole millisecond.
        val exact = now.truncatedTo(ChronoUnit.MILLIS)
        for ((label, at) in listOf(
            "Now" to exact,
            "Window's end" to exact.plus(AHEAD),
            "Just past it" to exact.plus(AHEAD).plusMillis(1),
        )) {
            ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 100, currency = "GHS", label = label, bookedAt = at, status = TxStatus.PENDING)
        }

        val view = ledgerView(account, ledger.walk(account), ledger.balance(account.id, BalanceBasis.CONFIRMED), emptyList(), exact, zone)

        assertEquals(listOf("Now"), view.past.map { it.label })
        assertEquals(listOf("Window's end"), view.ahead.map { it.label })
        assertEquals(1, view.beyond)
    }

    @Test
    fun `dates are read on the reader's calendar, not in UTC`() = runTest {
        val ledger = testLedger.open()
        val account = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 0)
        // Late on the 28th in UTC is already the 29th in Auckland and still the 28th in Lima.
        val lateEvening = Instant.parse("2026-11-28T23:30:00Z")
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 100, currency = "GHS", label = "Late", bookedAt = lateEvening)
        val after = lateEvening.plus(Duration.ofHours(1))

        val auckland = viewAt(ledger, account, after, ZoneId.of("Pacific/Auckland"))
        val lima = viewAt(ledger, account, after, ZoneId.of("America/Lima"))

        assertEquals("29 NOV", auckland.past.single().gutter)
        assertEquals("29 November", auckland.asOf)
        assertEquals("28 NOV", lima.past.single().gutter)
        assertEquals("28 November", lima.asOf)
    }

    private suspend fun viewAt(ledger: Ledger, account: AccountDto, at: Instant, zone: ZoneId) =
        ledgerView(account, ledger.walk(account), ledger.balance(account.id, BalanceBasis.CONFIRMED), emptyList(), at, zone)

    @Test
    fun `a move's side knows its move, and a due row says what marking it does`() = runTest {
        val ledger = testLedger.open()
        val cash = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 50_000)
        val bank = ledger.openAccount("Bank", AccountKind.BANK, "GHS", 0)
        val yesterday = now.minus(Duration.ofDays(1))
        val legs = ledger.recordTransfer(cash.id, bank.id, 20_000, "GHS", "To Bank", bookedAt = yesterday, status = TxStatus.PENDING)
        ledger.record(accountId = cash.id, direction = Direction.OUT, minorUnits = 1_000, currency = "GHS", label = "Water bill", bookedAt = yesterday, status = TxStatus.PENDING)
        ledger.record(accountId = cash.id, direction = Direction.IN, minorUnits = 3_000, currency = "GHS", label = "Susu", bookedAt = yesterday, status = TxStatus.PENDING)

        val view = ledgerView(cash, ledger.walk(cash), ledger.balance(cash.id, BalanceBasis.CONFIRMED), emptyList(), now, zone)

        val byLabel = view.past.associateBy { it.label }
        assertEquals(legs[0].transferId, byLabel.getValue("To Bank").transferId)
        assertEquals(null, byLabel.getValue("Water bill").transferId)
        assertEquals(
            mapOf("To Bank" to "Mark as moved", "Water bill" to "Mark as paid", "Susu" to "Mark as received"),
            view.past.associate { it.label to it.settleLabel },
        )
    }

    @Test
    fun `each kind of row opens its own way`() = runTest {
        val ledger = testLedger.open()
        val cash = ledger.openAccount("Cash", AccountKind.CASH, "GHS", 50_000)
        val bank = ledger.openAccount("Bank", AccountKind.BANK, "GHS", 0)
        val earlier = now.minus(Duration.ofDays(2))
        val legs = ledger.recordTransfer(cash.id, bank.id, 20_000, "GHS", "To Bank", bookedAt = earlier, status = TxStatus.CONFIRMED)
        ledger.record(accountId = cash.id, direction = Direction.OUT, minorUnits = 1_000, currency = "GHS", label = "Water bill", bookedAt = earlier)
        ledger.reconcile(cash.id, uniffi.mt_ffi.MoneyDto(25_000, "GHS"), now.minus(Duration.ofDays(1)))

        val view = ledgerView(cash, ledger.walk(cash), ledger.balance(cash.id, BalanceBasis.CONFIRMED), emptyList(), now, zone)
        val openings = view.past.associate { it.label to opening(it) }

        assertEquals(RowOpening.Move(legs[0].transferId!!), openings.getValue("To Bank"))
        assertEquals(RowOpening.Edit, openings.getValue("Water bill"))
        assertEquals(RowOpening.Correction, view.past.single { it.isCorrection }.let(::opening))
    }
}
