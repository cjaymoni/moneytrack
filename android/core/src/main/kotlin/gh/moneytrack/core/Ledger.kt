package gh.moneytrack.core

import java.io.File
import java.time.Instant
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.logging.Level
import java.util.logging.Logger
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import uniffi.mt_ffi.AccountBalanceDto
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.BalanceBasis
import uniffi.mt_ffi.BreakdownDto
import uniffi.mt_ffi.BridgeException
import uniffi.mt_ffi.BudgetDto
import uniffi.mt_ffi.BudgetPeriod
import uniffi.mt_ffi.BudgetViewDto
import uniffi.mt_ffi.CategorisationDto
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.CategoryKind
import uniffi.mt_ffi.ChangeDto
import uniffi.mt_ffi.ChangeObserver
import uniffi.mt_ffi.ChangedTable
import uniffi.mt_ffi.DailyDto
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.LessonDto
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.NewAccountDto
import uniffi.mt_ffi.NewBudgetDto
import uniffi.mt_ffi.NewCategoryDto
import uniffi.mt_ffi.NewRecurringDto
import uniffi.mt_ffi.NewTransactionDto
import uniffi.mt_ffi.OutlookDto
import uniffi.mt_ffi.ReconciledDto
import uniffi.mt_ffi.RecurringRuleDto
import uniffi.mt_ffi.RecurringViewDto
import uniffi.mt_ffi.Store
import uniffi.mt_ffi.TopUpDto
import uniffi.mt_ffi.TransactionDto
import uniffi.mt_ffi.TrendDto
import uniffi.mt_ffi.TxSource
import uniffi.mt_ffi.TxStatus
import uniffi.mt_ffi.WalkDto
import uniffi.mt_ffi.formatAmount
import uniffi.mt_ffi.openStore
import uniffi.mt_ffi.parseAmount
import uniffi.mt_ffi.walkBalance

/**
 * One person's ledger, open.
 *
 * A thin wrapper over the Rust store, and deliberately thin: everything that decides what a
 * number is lives below this, so the same question asked from iOS gets the same answer. What
 * is here is what is genuinely the platform's — where the file lives, how the key is kept,
 * and turning a stream of changes into a [Flow] the screens can collect.
 */
class Ledger private constructor(private val store: Store) : AutoCloseable {

    /** This installation's id, as carried on every row it writes. */
    val deviceId: String get() = store.deviceId()

    /** The revision of the last committed write. */
    val revision: ULong get() = store.revision()

    /** Opens an account. */
    suspend fun openAccount(
        name: String,
        kind: AccountKind,
        currency: String,
        openingMinorUnits: Long,
    ): AccountDto = store.createAccount(
        NewAccountDto(
            name = name,
            kind = kind,
            currency = currency,
            openingBalance = MoneyDto(minorUnits = openingMinorUnits, currency = currency),
        )
    )

    /** Every account, in display order. */
    suspend fun accounts(): List<AccountDto> = store.accounts()

    /**
     * Records a transaction. [bookedAt] is the caller's: an entry typed this evening for
     * yesterday's fare is booked yesterday, and a future-dated pending row is the forecast.
     */
    suspend fun record(
        accountId: String,
        direction: Direction,
        minorUnits: Long,
        currency: String,
        label: String,
        bookedAt: Instant = Instant.now(),
        status: TxStatus = TxStatus.CONFIRMED,
        source: TxSource = TxSource.MANUAL,
        counterparty: String? = null,
        categoryId: String? = null,
    ): TransactionDto = store.recordTransaction(
        NewTransactionDto(
            accountId = accountId,
            direction = direction,
            amount = MoneyDto(minorUnits = minorUnits, currency = currency),
            bookedAt = WIRE.format(bookedAt),
            categoryId = categoryId,
            label = label,
            counterparty = counterparty,
            note = null,
            status = status,
            source = source,
        )
    )

    /**
     * Gives a new ledger its starting categories. Safe on every open: a ledger that has ever
     * had a category is left alone. Returns whether it wrote any.
     */
    suspend fun seedCategories(): Boolean = store.seedCategories()

    /** Every category, in display order. */
    suspend fun categories(): List<CategoryDto> = store.categories()

    /** Files a row under [categoryId], or under none when it is null; returns the row as it stands. */
    suspend fun setCategory(transactionId: String, categoryId: String?): TransactionDto =
        store.setCategory(transactionId, categoryId)

    /**
     * Proposes a category for a row being typed: rules first, then the most recent row that
     * went the same way with the same counterparty or label. Only a category of
     * [direction]'s kind is proposed.
     * Nothing is written.
     */
    suspend fun suggestCategory(label: String, counterparty: String?, direction: Direction): CategorisationDto =
        store.suggestCategory(label, counterparty, direction)

    /** Every live row in one account, oldest first. */
    suspend fun transactions(accountId: String): List<TransactionDto> =
        store.transactionsForAccount(accountId)

    /**
     * One account's rows with the balance after each, walked in Rust.
     *
     * The walk is made from exactly the rows returned beside it — one read, then a walk of
     * that read — so the screen never pairs a walk with a different read of the rows. It is
     * not one transaction with anything else the screen reads: the confirmed balance is a
     * second call, and a write can land between the two. [BalanceBasis.PROJECTED] admits pending rows, which is what
     * lets one list run from history through today into the forecast.
     */
    suspend fun walk(
        account: AccountDto,
        basis: BalanceBasis = BalanceBasis.PROJECTED,
    ): Walked {
        val rows = store.transactionsForAccount(account.id)
        return Walked(rows = rows, walk = walkBalance(account, rows, basis))
    }

    /** What one account holds. */
    suspend fun balance(
        accountId: String,
        basis: BalanceBasis = BalanceBasis.CONFIRMED,
    ): MoneyDto = store.accountBalance(accountId, basis)

    /** What every account holds, in one pass over the rows. */
    suspend fun balances(
        basis: BalanceBasis = BalanceBasis.CONFIRMED,
    ): List<AccountBalanceDto> = store.accountBalances(basis)

    /**
     * Money in and out for [months] months ending with [until], one per currency held,
     * counting what has happened. Every figure, scale and bar height is Rust's.
     */
    suspend fun trend(until: YearMonth, months: Int, zone: ZoneId): List<TrendDto> {
        val first = until.minusMonths(months - 1L)
        return store.trend(
            untilYear = until.year,
            untilMonth = until.monthValue.toUByte(),
            months = months.toUByte(),
            zone = zoneTable(zone, first.atDay(1), until.atEndOfMonth()),
        )
    }

    /** One month's spending day by day, one per currency held. */
    suspend fun daily(month: YearMonth, zone: ZoneId): List<DailyDto> =
        store.daily(month.year, month.monthValue.toUByte(), zoneTable(zone, month.atDay(1), month.atEndOfMonth()))

    /** One month's money in and out by category, one per currency held. */
    suspend fun breakdown(
        month: YearMonth,
        zone: ZoneId,
        basis: BalanceBasis = BalanceBasis.CONFIRMED,
    ): List<BreakdownDto> =
        store.breakdown(month.year, month.monthValue.toUByte(), basis, zoneTable(zone, month.atDay(1), month.atEndOfMonth()))

    /**
     * Where each account is headed over [days] days from [from], and the first row that runs
     * it short. One per account, never pooled: a surplus in one does not cover another until
     * someone moves it. Archived accounts are left out.
     */
    suspend fun outlook(from: Instant, days: Int): List<OutlookDto> =
        store.outlook(WIRE.format(from), days.toUShort())

    /** Sets a budget from the start of the period [today] falls in. */
    suspend fun createBudget(
        categoryId: String?,
        period: BudgetPeriod,
        capMinorUnits: Long,
        currency: String,
        warnAtBps: Int,
        today: LocalDate,
    ): BudgetDto = store.createBudget(
        NewBudgetDto(
            categoryId = categoryId,
            period = period,
            cap = MoneyDto(minorUnits = capMinorUnits, currency = currency),
            warnAtBps = warnAtBps.toUShort(),
        ),
        today.toString(),
    )

    /** Changes a budget's limit and warning from this period on; earlier periods keep theirs. */
    suspend fun changeBudget(budgetId: String, cap: MoneyDto, warnAtBps: Int, today: LocalDate): BudgetDto =
        store.changeBudget(budgetId, cap, warnAtBps.toUShort(), today.toString())

    /** Removes a budget. */
    suspend fun deleteBudget(budgetId: String) = store.deleteBudget(budgetId)

    /**
     * Every budget with its name and where it stands on [today], now and with this period's
     * planned payments. The zone table covers this calendar year and a week either side,
     * which holds every period a budget can be in today — a yearly one, or a weekly one that
     * crosses New Year.
     */
    suspend fun budgetViews(today: LocalDate, zone: ZoneId): List<BudgetViewDto> {
        val yearStart = today.withDayOfYear(1)
        val table = zoneTable(zone, yearStart.minusDays(WEEK), yearStart.plusYears(1).plusDays(WEEK))
        return store.budgetViews(today.toString(), table)
    }

        /**
     * Starts a series and writes its planned rows for the year ahead. It is reckoned for good
     * at the offset in [series], stored in the spelling every client reads. A first date in
     * the past writes the dates already gone as planned rows too.
     */
    suspend fun createRecurring(series: NewRecurringDto, today: LocalDate): RecurringRuleDto =
        store.createRecurring(series, today.toString())

    /**
     * Writes the next stretch of planned rows for any series that has fallen behind, each in
     * its own zone. A series that will not top up is named in the result; the rest still do.
     */
    suspend fun topUp(today: LocalDate): TopUpDto = store.topUp(today.toString())

    /** Stops a series; its planned rows still to come are removed. Returns how many. */
    suspend fun stopRecurring(recurringId: String): Int = store.stopRecurring(recurringId).toInt()

    /** Every series with its account's name and its next date from [today]. */
    suspend fun recurringViews(today: LocalDate): List<RecurringViewDto> = store.recurringViews(today.toString())

    /** Marks a planned row as happened — paid, or received — and returns it as it stands. */
    suspend fun markHappened(transactionId: String): TransactionDto = store.markHappened(transactionId)

    

        /**
     * Corrects an account to what was counted in it at [at]: one confirmed adjustment row if
     * the count differs from the confirmed balance, nothing if it agrees.
     */
    suspend fun reconcile(accountId: String, counted: MoneyDto, at: Instant = Instant.now()): ReconciledDto =
        store.reconcile(accountId, counted, WIRE.format(at))

    /** Deletes a row, keeping a tombstone for sync. Undoes a count's adjustment. */
    suspend fun deleteTransaction(transactionId: String) = store.deleteTransaction(transactionId)

    /** Adds a category at the end of the list, optionally inside one of its kind. */
    suspend fun createCategory(name: String, kind: CategoryKind, parentId: String?): CategoryDto =
        store.createCategory(NewCategoryDto(name = name, kind = kind, parentId = parentId))

    /** Renames a category; nothing else about it changes. */
    suspend fun renameCategory(categoryId: String, name: String): CategoryDto = store.renameCategory(categoryId, name)

    /**
     * Deletes a category, moving its rows, regular payments and rules to [moveTo], or to no
     * category, in which case its rules go too.
     */
    suspend fun deleteCategory(categoryId: String, moveTo: String?) = store.deleteCategory(categoryId, moveTo)

    /**
     * Files every row in [transactionIds] under [categoryId], and learns [remember] as a rule
     * for future rows. Returns how many rows changed.
     */
    suspend fun fileMany(transactionIds: List<String>, categoryId: String?, remember: LessonDto?): Int =
        store.fileMany(transactionIds, categoryId, remember).toInt()

    /** Every row filed under no category, oldest first, transfers left out. */
    suspend fun uncategorised(): List<TransactionDto> = store.uncategorised()

    /**
     * Writes, as they commit.
     *
     * This is what replaces drift's live queries on this platform: a screen collects the
     * flow and re-runs the queries the change touched. Collection ending unsubscribes.
     */
    fun changes(): Flow<ChangeDto> = callbackFlow {
        val observer = object : ChangeObserver {
            override fun changed(change: ChangeDto) {
                trySend(change)
            }
        }
        val subscription = store.subscribe(observer)
        awaitClose { unsubscribe(subscription) }
    }

    /**
     * A signal to read, now and after every write that touches any of [tables].
     *
     * The first signal is sent once the subscription is live, not before. A screen that
     * reads on each signal therefore cannot miss a write committed while it was
     * subscribing — which a read made first and a subscription made second can, and does.
     * Signals conflate: a burst of writes is one re-read, not one per write.
     */
    fun touches(tables: Set<ChangedTable>): Flow<Unit> = callbackFlow {
        val observer = object : ChangeObserver {
            override fun changed(change: ChangeDto) {
                if (change.tables.any(tables::contains)) trySend(Unit)
            }
        }
        val subscription = store.subscribe(observer)
        send(Unit)
        awaitClose { unsubscribe(subscription) }
    }.conflate()

    /**
     * Closes the ledger. Every later call throws [IllegalStateException]; a flow from
     * [touches] or [changes] that is still collected ends quietly when it is cancelled.
     */
    override fun close() = store.close()

    /**
     * Removes an observer on the way out of a flow. A closed store has already dropped its
     * observers, so its refusal is the one thing here that is expected and not a fault;
     * anything else — a poisoned lock — still propagates.
     */
    private fun unsubscribe(subscription: ULong) {
        try {
            store.unsubscribe(subscription)
        } catch (closed: IllegalStateException) {
            return
        }
    }

    companion object {
        /** A week either side of a budget year, for a weekly period that crosses New Year. */
        private const val WEEK = 7L

        


        /** The wire spelling of an instant: RFC 3339, UTC, which is what the store reads. */
        private val WIRE: DateTimeFormatter =
            DateTimeFormatter.ISO_INSTANT

        /** Opens the ledger at [file], encrypted under [key]: 32 raw bytes. */
        suspend fun open(file: File, key: ByteArray): Ledger =
            Ledger(openStore(file.absolutePath, key))
    }
}

/** An account's rows, and the walk over exactly those rows. */
data class Walked(val rows: List<TransactionDto>, val walk: WalkDto)

/**
 * Reads what a person typed as an amount in [currency], in Rust.
 *
 * Strict by design — no thousands separators, never more places than the currency has —
 * because rounding what someone typed is how a ledger starts disagreeing with reality.
 *
 * @throws uniffi.mt_ffi.BridgeException.InvalidAmount with a reason fit to show.
 */
fun parseMoney(input: String, currency: String): MoneyDto = parseAmount(input, currency)

/**
 * The amount as the currency's own number of decimal places, formatted in Rust.
 *
 * Where the decimal point goes is a property of the currency — two places for the cedi, none
 * for the CFA franc — and the registry that knows it is in `mt-core`. A screen that divides
 * by a hundred in Kotlin is right until the first West African row arrives, and then quietly
 * wrong by a factor of a hundred.
 *
 * An amount Rust will not format — a currency this build does not know, which only a row
 * from a newer client could carry — shows as a dash rather than a guessed figure, and the
 * refusal is logged so the row can be found.
 */
fun MoneyDto.plainText(): String = try {
    formatAmount(this)
} catch (refused: BridgeException) {
    UNFORMATTED.log(Level.WARNING, "format $minorUnits minor units of $currency", refused)
    "—"
}

/** Where [plainText]'s refusals are logged. */
private val UNFORMATTED: Logger = Logger.getLogger("gh.moneytrack.core")
