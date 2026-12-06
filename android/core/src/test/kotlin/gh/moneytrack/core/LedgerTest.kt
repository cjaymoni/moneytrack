package gh.moneytrack.core

import java.nio.file.Files
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.BalanceBasis
import uniffi.mt_ffi.BridgeException
import uniffi.mt_ffi.ChangedTable
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.StoreException
import uniffi.mt_ffi.TxStatus
import uniffi.mt_ffi.WhatIfDto
import java.time.Instant

/**
 * The round trip, from Kotlin: open a real encrypted database, write to it, and read a
 * balance back out of Rust.
 *
 * This is the test phase 1a existed for. It runs on the JVM against the library built for
 * this laptop, so it takes a second rather than an emulator boot — and the same calls run on
 * a handset against the same Rust.
 */
class LedgerTest {
    private val directory = Files.createTempDirectory("moneytrack").toFile()
    private val file get() = directory.resolve("ledger.db")
    private val key = ByteArray(LedgerKey.BYTE_COUNT) { 7 }

    @AfterTest
    fun cleanUp() {
        directory.deleteRecursively()
    }

    @Test
    fun `a balance comes back from rust`() = runTest {
        val ledger = Ledger.open(file, key)

        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 25_000)
        ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 4_050,
            currency = "GHS",
            label = "Trotro",
        )
        val balance = ledger.balance(account.id)

        assertEquals(20_950, balance.minorUnits)
        assertEquals("GHS", balance.currency)
        assertEquals("209.50", balance.plainText())
    }

    @Test
    fun `the file is encrypted at rest`() = runTest {
        val ledger = Ledger.open(file, key)
        ledger.openAccount("Kɔkɔɔ savings", AccountKind.BANK, "GHS", 1)

        val raw = file.readBytes()

        assertFalse(
            raw.take(15).toByteArray().contentEquals("SQLite format 3".toByteArray()),
            "the database opens as a plain SQLite file",
        )
        assertFalse(
            String(raw, Charsets.ISO_8859_1).contains("Kɔkɔɔ savings"),
            "an account name is readable in the file on disk",
        )
    }

    @Test
    fun `the wrong key is refused`() = runTest {
        Ledger.open(file, key).openAccount("Wallet", AccountKind.MOMO, "GHS", 1)

        assertFailsWith<StoreException.Unreadable> {
            Ledger.open(file, ByteArray(LedgerKey.BYTE_COUNT) { 9 })
        }
    }

    @Test
    fun `a pending row is the forecast and not the balance`() = runTest {
        val ledger = Ledger.open(file, key)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 25_000)

        ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 90_000,
            currency = "GHS",
            label = "Rent",
            bookedAt = java.time.Instant.now().plusSeconds(14 * 24 * 60 * 60),
            status = TxStatus.PENDING,
        )

        assertEquals(25_000, ledger.balance(account.id, BalanceBasis.CONFIRMED).minorUnits)
        assertEquals(-65_000, ledger.balance(account.id, BalanceBasis.PROJECTED).minorUnits)
    }

    @Test
    fun `a change reaches the flow`() = runBlocking {
        val ledger = Ledger.open(file, key)
        val received = async(Dispatchers.Default) { ledger.changes().first() }

        // The subscription is registered when the flow is collected, and that happens on
        // another thread. Rather than guess how long that takes, write until one lands.
        withTimeout(5_000) {
            while (!received.isCompleted) {
                ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
                delay(20)
            }
        }

        assertEquals(listOf(ChangedTable.ACCOUNTS), received.await().tables)
    }

    @Test
    fun `an id that is not a uuid names the field`() = runTest {
        val ledger = Ledger.open(file, key)

        val error = assertFailsWith<StoreException.Value> { ledger.balance("wallet-1") }

        assertTrue(
            error.message!!.contains("account_id is not a UUID"),
            "the refusal does not name the field: ${error.message}",
        )
    }

    @Test
    fun `a row reads back as it was written`() = runTest {
        val ledger = Ledger.open(file, key)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)

        val written = ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 1_234,
            currency = "GHS",
            label = "Kɔkɔɔ — ₵ fare 🚐",
        )

        assertContentEquals(listOf(written), ledger.transactions(account.id))
        assertEquals(ledger.deviceId, written.sync.deviceId)
    }

    @Test
    fun `the walk carries the balance after every row, forecast included`() = runTest {
        val ledger = Ledger.open(file, key)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        val now = java.time.Instant.now()
        ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 2_500,
            currency = "GHS",
            label = "Market",
            bookedAt = now.minusSeconds(3_600),
            counterparty = "Makola",
        )
        ledger.record(
            accountId = account.id,
            direction = Direction.IN,
            minorUnits = 40_000,
            currency = "GHS",
            label = "Salary",
            bookedAt = now.plusSeconds(7 * 24 * 60 * 60),
            status = TxStatus.PENDING,
        )

        val walked = ledger.walk(account)

        assertEquals(listOf("Market", "Salary"), walked.rows.map { it.label })
        assertEquals("Makola", walked.rows.first().counterparty)
        assertEquals(listOf(7_500L, 47_500L), walked.walk.entries.map { it.balanceAfter.minorUnits })
        assertEquals(walked.rows.map { it.id }, walked.walk.entries.map { it.transactionId })
    }

    @Test
    fun `the confirmed walk leaves the forecast out`() = runTest {
        val ledger = Ledger.open(file, key)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        ledger.record(
            accountId = account.id,
            direction = Direction.IN,
            minorUnits = 40_000,
            currency = "GHS",
            label = "Salary",
            bookedAt = java.time.Instant.now().plusSeconds(86_400),
            status = TxStatus.PENDING,
        )

        val walked = ledger.walk(account, BalanceBasis.CONFIRMED)

        assertEquals(10_000, walked.walk.closing.minorUnits)
    }

    @Test
    fun `an amount is read in rust, to the currency's places`() {
        assertEquals(1_250, parseMoney("12.50", "GHS").minorUnits)
        assertEquals(700, parseMoney("7", "GHS").minorUnits)
    }

    @Test
    fun `an amount rust will not read says why`() {
        val thousands = assertFailsWith<BridgeException.InvalidAmount> { parseMoney("1,200", "GHS") }
        assertTrue(thousands.reason.isNotBlank())
        assertFailsWith<BridgeException.InvalidAmount> { parseMoney("1.234", "GHS") }
        assertFailsWith<BridgeException.InvalidAmount> { parseMoney("", "GHS") }
    }

    @Test
    fun `touches signals once live, then on writes to its tables only`() = runBlocking {
        val ledger = Ledger.open(file, key)
        val signals = kotlinx.coroutines.channels.Channel<Unit>(kotlinx.coroutines.channels.Channel.UNLIMITED)
        val watching = launch(Dispatchers.Default) {
            ledger.touches(setOf(ChangedTable.TRANSACTIONS)).collect { signals.send(it) }
        }

        // The first signal means the subscription is live, so nothing written after it can be missed.
        withTimeout(5_000) { signals.receive() }

        // Checked on its own, before any write that should signal: signals conflate, so a
        // stray one from the account would otherwise merge into the row's and go unseen.
        // The window is generous next to a signal's few microseconds of delivery.
        ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0).also { account ->
            assertNull(withTimeoutOrNull(QUIET_MILLIS) { signals.receive() }, "opening an account signalled a transactions reader")
            ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 100, currency = "GHS", label = "Fare")
        }

        withTimeout(5_000) { signals.receive() }
        watching.cancel()
    }

    @Test
    fun `a new ledger is seeded once, and a row can be filed and refiled`() = runTest {
        val ledger = Ledger.open(file, key)
        assertTrue(ledger.seedCategories())
        assertFalse(ledger.seedCategories())
        val categories = ledger.categories()
        val transport = categories.first { it.name == "Transport" }
        val food = categories.first { it.name == "Food & groceries" }
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)

        val row = ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 500,
            currency = "GHS",
            label = "Trotro",
            categoryId = transport.id,
        )
        assertEquals(transport.id, row.categoryId)

        assertEquals(1, ledger.fileMany(listOf(row.id), food.id, remember = null))
        assertEquals(food.id, ledger.transaction(row.id).categoryId)
        assertEquals(1, ledger.fileMany(listOf(row.id), null, remember = null))
        assertEquals(null, ledger.transaction(row.id).categoryId)
    }

    @Test
    fun `a category that is not there is refused by name`() = runTest {
        val ledger = Ledger.open(file, key)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)

        val refused = assertFailsWith<StoreException.NotFound> {
            ledger.record(
                accountId = account.id,
                direction = Direction.OUT,
                minorUnits = 500,
                currency = "GHS",
                label = "Trotro",
                categoryId = "00000000-0000-0000-0000-000000000000",
            )
        }
        assertEquals("category", refused.entity)
    }

    @Test
    fun `an edit changes the row in place and a delete takes it out`() = runTest {
        val ledger = Ledger.open(file, key)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        val row = ledger.record(account.id, Direction.OUT, 1_000, "GHS", "Trotro")

        val edited = ledger.editTransaction(
            transactionId = row.id,
            direction = Direction.OUT,
            minorUnits = 2_500,
            currency = "GHS",
            label = "Taxi",
            bookedAt = Instant.parse(row.bookedAt),
            status = TxStatus.CONFIRMED,
            counterparty = "Kofi",
            categoryId = null,
            note = null,
            expectedUpdatedAt = row.sync.updatedAt,
        )

        assertEquals(row.id, edited.id)
        assertEquals("Taxi", edited.label)
        assertEquals("Kofi", edited.counterparty)
        assertEquals(7_500, ledger.balance(account.id).minorUnits)
        ledger.deleteTransaction(row.id)
        assertEquals(10_000, ledger.balance(account.id).minorUnits)
        assertFailsWith<StoreException.NotFound> { ledger.transaction(row.id) }
    }

    @Test
    fun `an edit over a row that changed since it was read is refused`() = runTest {
        val ledger = Ledger.open(file, key)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        val opened = ledger.record(account.id, Direction.OUT, 1_000, "GHS", "Trotro")
        val at = Instant.parse(opened.bookedAt)
        ledger.editTransaction(opened.id, Direction.OUT, 1_000, "GHS", "Taxi", at, TxStatus.CONFIRMED, null, null, null, opened.sync.updatedAt)

        val refused = assertFailsWith<StoreException.Conflict> {
            ledger.editTransaction(opened.id, Direction.OUT, 1_000, "GHS", "Bus", at, TxStatus.CONFIRMED, null, null, null, opened.sync.updatedAt)
        }
        assertEquals("this entry changed since you opened it", refused.reason)
        assertEquals("Taxi", ledger.transaction(opened.id).label)
    }

    @Test
    fun `editing a balance correction is refused with its reason`() = runTest {
        val ledger = Ledger.open(file, key)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        val adjustment = ledger.reconcile(account.id, uniffi.mt_ffi.MoneyDto(9_000, "GHS")).adjustment!!

        val refused = assertFailsWith<StoreException.Invalid> {
            ledger.editTransaction(
                adjustment.id, Direction.OUT, 1, "GHS", "x", Instant.parse(adjustment.bookedAt),
                TxStatus.CONFIRMED, null, null, null, adjustment.sync.updatedAt,
            )
        }
        assertEquals("a balance correction is undone and counted again, not edited", refused.reason)
    }

    @Test
    fun `a label filed before is proposed again, from history`() = runTest {
        val ledger = Ledger.open(file, key)
        ledger.seedCategories()
        val transport = ledger.categories().first { it.name == "Transport" }
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.record(
            accountId = account.id,
            direction = Direction.OUT,
            minorUnits = 500,
            currency = "GHS",
            label = "Trotro",
            categoryId = transport.id,
        )

        val seen = ledger.suggestCategory("trotro", null, Direction.OUT)
        val unseen = ledger.suggestCategory("Waakye", null, Direction.OUT)

        assertEquals(transport.id, seen.categoryId)
        assertEquals(uniffi.mt_ffi.VerdictBasis.HISTORY, seen.basis)
        assertEquals(null, unseen.categoryId)
        assertEquals(uniffi.mt_ffi.VerdictBasis.UNMATCHED, unseen.basis)
    }

    @Test
    fun `a closed ledger refuses reads, and a flow still watching it ends quietly`() = runBlocking {
        val ledger = Ledger.open(file, key)
        val signals = kotlinx.coroutines.channels.Channel<Unit>(kotlinx.coroutines.channels.Channel.UNLIMITED)
        val watching = launch(Dispatchers.Default) {
            ledger.touches(setOf(ChangedTable.TRANSACTIONS)).collect { signals.send(it) }
        }
        withTimeout(5_000) { signals.receive() }

        ledger.close()
        assertFailsWith<IllegalStateException> { ledger.accounts() }

        // Unsubscribing from a closed store is refused; the flow must not turn that into a crash.
        watching.cancel()
        watching.join()
        assertTrue(watching.isCancelled)
    }

    @Test
    fun `touching a closed ledger fails when collected, not when built`() = runBlocking {
        val ledger = Ledger.open(file, key)
        val touches = ledger.touches(setOf(ChangedTable.TRANSACTIONS))
        ledger.close()

        assertFailsWith<IllegalStateException> { touches.first() }
        Unit
    }

    @Test
    fun `the reports come back from rust for the phone's own ledger`() = runTest {
        val ledger = Ledger.open(file, key)
        val zone = java.time.ZoneId.of("Europe/London")
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 2_500, currency = "GHS", label = "Fare", bookedAt = java.time.Instant.parse("2026-10-27T09:00:00Z"))
        ledger.record(accountId = account.id, direction = Direction.OUT, minorUnits = 9_000, currency = "GHS", label = "Rent", bookedAt = java.time.Instant.parse("2026-11-20T09:00:00Z"), status = TxStatus.PENDING)

        val trend = ledger.trend(java.time.YearMonth.of(2026, 11), 6, zone).single()
        val daily = ledger.daily(java.time.YearMonth.of(2026, 10), zone).single()
        val spending = ledger.breakdown(java.time.YearMonth.of(2026, 10), zone).single()
        val outlook = ledger.outlook(java.time.Instant.parse("2026-11-10T09:00:00Z"), 30).single()

        assertEquals(6, trend.months.size)
        assertEquals(2_500L, trend.months[4].spending.minorUnits)
        assertEquals(31, daily.days.size)
        assertEquals(2_500L, daily.days[26].spending.minorUnits)
        assertEquals(2_500L, spending.spending.total.minorUnits)
        assertEquals(uniffi.mt_ffi.Shortfall.AT, outlook.shortfall)
        assertEquals(-1_500L, outlook.low.minorUnits)
    }

    @Test
    fun `budgets, a series and marking a row paid come back from rust`() = runTest {
        val ledger = Ledger.open(file, key)
        val zone = java.time.ZoneId.of("Europe/London")
        val today = java.time.LocalDate.of(2026, 11, 20)
        val account = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.createBudget(null, uniffi.mt_ffi.BudgetPeriod.MONTHLY, 50_000, "GHS", 8_000, today)
        val rule = ledger.createRecurring(
            uniffi.mt_ffi.NewRecurringDto(
                accountId = account.id, direction = Direction.OUT, amount = uniffi.mt_ffi.MoneyDto(10_000, "GHS"),
                categoryId = null, label = "Rent", counterparty = null, freq = uniffi.mt_ffi.RecurrenceFreq.MONTHLY,
                interval = 1u, startsOn = "2026-11-01", endsOn = null, offsetSeconds = 0,
            ),
                        today,
        )

        val first = ledger.transactions(account.id).first()
        assertEquals(TxStatus.PENDING, first.status)
        assertEquals(TxStatus.CONFIRMED, ledger.markHappened(first.id).status)
        val budget = ledger.budgetViews(today, zone).single()
        assertEquals(10_000L, budget.now!!.spent.minorUnits)
        assertEquals("2026-12-01", ledger.recurringViews(today).single().nextOn)
        assertEquals(0u, ledger.topUp(today).written)
        assertTrue(ledger.stopRecurring(rule.id) > 0)
    }

    @Test
    fun `deleting a ledger removes it and the files beside it, and a fresh one opens in its place`() = runBlocking {
        val ledger = Ledger.open(file, key)
        ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        ledger.close()
        directory.resolve("ledger.db-journal").writeText("a journal from a crash")
        val other = directory.resolve("notes.txt").apply { writeText("not the ledger's") }

        Ledger.deleteFiles(file)

        assertEquals(listOf("notes.txt"), directory.list()!!.toList())
        assertTrue(other.exists())
        Ledger.open(file, key).use { assertTrue(it.accounts().isEmpty()) }
    }

    @Test
    fun `deleting a ledger that is not there is fine`() {
        Ledger.deleteFiles(file)
        assertFalse(file.exists())
    }

    @Test
    fun `a file that will not delete is named, and the database is kept until its log is gone`() {
        file.writeText("the database")
        // A folder with something in it is a file `delete` refuses.
        directory.resolve("ledger.db-wal").apply { mkdirs() }.resolve("inside").writeText("x")

        val refused = assertFailsWith<java.io.IOException> { Ledger.deleteFiles(file) }

        assertEquals("could not delete ledger.db-wal", refused.message)
        assertTrue(file.exists())
    }

    private companion object {
        /** How long to wait to be sure a signal is not coming. */
        const val QUIET_MILLIS = 300L
    }

    @Test
    fun `a move shifts both balances and comes back as a pair`() = runTest {
        val ledger = Ledger.open(file, key)
        val wallet = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 50_000)
        val bank = ledger.openAccount("Bank", AccountKind.BANK, "GHS", 0)

        val legs = ledger.recordTransfer(wallet.id, bank.id, 20_000, "GHS", "To Bank")

        assertEquals(listOf(Direction.OUT, Direction.IN), legs.map { it.direction })
        assertEquals(legs[0].transferId, legs[1].transferId)
        assertEquals(30_000, ledger.balance(wallet.id).minorUnits)
        assertEquals(20_000, ledger.balance(bank.id).minorUnits)

        ledger.deleteTransfer(legs[0].transferId!!)
        assertEquals(50_000, ledger.balance(wallet.id).minorUnits)
        ledger.close()
    }

    @Test
    fun `a move to the same account is refused`() = runTest {
        val ledger = Ledger.open(file, key)
        val wallet = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 50_000)

        assertFailsWith<StoreException.Invalid> {
            ledger.recordTransfer(wallet.id, wallet.id, 20_000, "GHS", "Nowhere")
        }
        ledger.close()
    }

    @Test
    fun `skipping a planned row lifts the outlook without writing`() = runTest {
        val ledger = Ledger.open(file, key)
        val wallet = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        val now = Instant.parse("2026-11-10T09:00:00Z")
        val rent = ledger.record(
            accountId = wallet.id,
            direction = Direction.OUT,
            minorUnits = 15_000,
            currency = "GHS",
            label = "Rent",
            bookedAt = Instant.parse("2026-11-20T09:00:00Z"),
            status = TxStatus.PENDING,
        )

        val skipped = ledger.outlook(now, 30, listOf(WhatIfDto.Skip(rent.id)))
        val base = ledger.outlook(now, 30)

        assertEquals(10_000, skipped.single().low.minorUnits)
        assertEquals(-5_000, base.single().low.minorUnits)
        assertTrue(ledger.whatIfSuggestions(now, 30).isEmpty())
        ledger.close()
    }
}
