package gh.moneytrack.app.ledger

import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.ui.MINUS
import java.time.Duration
import java.time.Instant
import java.time.ZoneId
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.test.runTest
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
}
