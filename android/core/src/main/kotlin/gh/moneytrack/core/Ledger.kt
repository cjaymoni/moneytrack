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
import uniffi.mt_ffi.AcceptanceDto
import uniffi.mt_ffi.AccountBalanceDto
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.BackupSummaryDto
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
import uniffi.mt_ffi.CsvDelimiter
import uniffi.mt_ffi.CsvMappingDto
import uniffi.mt_ffi.CsvPreviewDto
import uniffi.mt_ffi.DailyDto
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.ImportedDto
import uniffi.mt_ffi.InboxCountDto
import uniffi.mt_ffi.InboxDto
import uniffi.mt_ffi.LessonDto
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.NewAccountDto
import uniffi.mt_ffi.NewBudgetDto
import uniffi.mt_ffi.NewCategoryDto
import uniffi.mt_ffi.NewRecurringDto
import uniffi.mt_ffi.NewTransactionDto
import uniffi.mt_ffi.NewTransferDto
import uniffi.mt_ffi.OutlookDto
import uniffi.mt_ffi.ReconciledDto
import uniffi.mt_ffi.RecurringRuleDto
import uniffi.mt_ffi.RecurringViewDto
import uniffi.mt_ffi.ReportDto
import uniffi.mt_ffi.SealedInvitationDto
import uniffi.mt_ffi.SharedLedgerDto
import uniffi.mt_ffi.StatementFormat
import uniffi.mt_ffi.Store
import uniffi.mt_ffi.SyncReportDto
import uniffi.mt_ffi.TopUpDto
import uniffi.mt_ffi.TransactionDto
import uniffi.mt_ffi.TransactionEditDto
import uniffi.mt_ffi.TrendDto
import uniffi.mt_ffi.TxSource
import uniffi.mt_ffi.TxStatus
import uniffi.mt_ffi.WalkDto
import uniffi.mt_ffi.WhatIfDto
import uniffi.mt_ffi.WhatIfSuggestionDto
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

    /**
     * Changes a row already written; its account stays the same. [expectedUpdatedAt] is the
     * row's `sync.updatedAt` as it was read, so a row that changed meanwhile, here or by sync,
     * is refused rather than overwritten; null writes regardless. The store also refuses one
     * side of a move and a balance correction, each with its reason.
     */
    suspend fun editTransaction(
        transactionId: String,
        direction: Direction,
        minorUnits: Long,
        currency: String,
        label: String,
        bookedAt: Instant,
        status: TxStatus,
        counterparty: String?,
        categoryId: String?,
        note: String?,
        expectedUpdatedAt: String?,
    ): TransactionDto = store.editTransaction(
        transactionId,
        TransactionEditDto(
            direction = direction,
            amount = MoneyDto(minorUnits = minorUnits, currency = currency),
            bookedAt = WIRE.format(bookedAt),
            categoryId = categoryId,
            label = label,
            counterparty = counterparty,
            note = note,
            status = status,
            expectedUpdatedAt = expectedUpdatedAt,
        ),
    )

    /** One live row by id; throws [StoreException.NotFound] once it has been deleted. */
    suspend fun transaction(transactionId: String): TransactionDto = store.transaction(transactionId)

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
     * The report on [first] to [last], both local dates in [zone] and inclusive: every row
     * that happened, one section per currency, totals as [breakdown] gives them.
     * Rust refuses an end before the start or a span longer than a year.
     */
    suspend fun report(first: LocalDate, last: LocalDate, zone: ZoneId): ReportDto =
        store.report(first.toString(), last.toString(), zoneTable(zone, first, last))

    /** The same report as a CSV file's text, header first, made safe to open in a spreadsheet. */
    suspend fun reportCsv(first: LocalDate, last: LocalDate, zone: ZoneId): String =
        store.reportCsv(first.toString(), last.toString(), zoneTable(zone, first, last))

    /**
     * Where each account is headed over [days] days from [from], and the first row that runs
     * it short. One per account, never pooled: a surplus in one does not cover another until
     * someone moves it. Archived accounts are left out.
     */
    suspend fun outlook(from: Instant, days: Int): List<OutlookDto> =
        store.outlook(WIRE.format(from), days.toUShort())

    /**
     * The outlook with [whatIfs] applied to the planned rows first. Nothing is written: a
     * what-if lives only in the forecast it was asked of.
     */
    suspend fun outlook(from: Instant, days: Int, whatIfs: List<WhatIfDto>): List<OutlookDto> =
        store.outlookWhatIf(WIRE.format(from), days.toUShort(), whatIfs)

    /** What-ifs worth offering over the window, at most one of each kind. */
    suspend fun whatIfSuggestions(from: Instant, days: Int): List<WhatIfSuggestionDto> =
        store.whatIfSuggestions(WIRE.format(from), days.toUShort())

    /**
     * Moves money between two of the person's own accounts, in the same currency. Both sides
     * are written or neither is; they come back with the side leaving first.
     */
    suspend fun recordTransfer(
        fromAccountId: String,
        toAccountId: String,
        minorUnits: Long,
        currency: String,
        label: String,
        bookedAt: Instant = Instant.now(),
        status: TxStatus = TxStatus.CONFIRMED,
    ): List<TransactionDto> = store.recordTransfer(
        NewTransferDto(
            fromAccountId = fromAccountId,
            toAccountId = toAccountId,
            amount = MoneyDto(minorUnits = minorUnits, currency = currency),
            bookedAt = WIRE.format(bookedAt),
            label = label,
            note = null,
            status = status,
        )
    )

    /** Removes both sides of a transfer. */
    suspend fun deleteTransfer(transferId: String) = store.deleteTransfer(transferId)

    /** Marks both sides of a planned transfer as having happened. */
    suspend fun settleTransfer(transferId: String) = store.settleTransfer(transferId)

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
     * Splits the start of a CSV file into cells for choosing which column is which, with the
     * mapping last used for [accountId]. [delimiter] is guessed when null.
     */
    suspend fun previewCsv(accountId: String, content: ByteArray, delimiter: CsvDelimiter? = null): CsvPreviewDto =
        store.previewCsv(accountId, content, delimiter)

    /**
     * Reads a statement into the inbox, each new line with a proposed category. A CSV file
     * needs [mapping]; an OFX file must not have one.
     *
     * Each date becomes the start of that day in [zone]. The table covers
     * [STATEMENT_YEARS_BACK] years before [today] to a year after: wider than any statement a
     * bank exports, and a date outside it is refused in Rust rather than placed wrongly.
     */
    suspend fun importStatement(
        accountId: String,
        fileName: String?,
        format: StatementFormat,
        content: ByteArray,
        mapping: CsvMappingDto?,
        today: LocalDate,
        zone: ZoneId,
    ): ImportedDto = store.importStatement(
        accountId,
        fileName,
        format,
        content,
        mapping,
        zoneTable(zone, today.minusYears(STATEMENT_YEARS_BACK), today.plusYears(1)),
    )

    /** The oldest lines waiting for review, each with the rows it might duplicate. */
    suspend fun inbox(): InboxDto = store.inbox()

    /** How many lines wait, in all and per account. */
    suspend fun inboxCount(): InboxCountDto = store.inboxCount()

    /** Accepts lines into the ledger, all or none; returns the rows written in the order asked. */
    suspend fun acceptLines(lines: List<AcceptanceDto>): List<TransactionDto> = store.acceptLines(lines)

    /** Settles a line as the same event as [transactionId], marking that row as happened if it was planned. */
    suspend fun mergeLine(lineId: String, transactionId: String) = store.mergeLine(lineId, transactionId)

    /** Settles a line as not worth recording. */
    suspend fun rejectLine(lineId: String) = store.rejectLine(lineId)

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
     * Writes the whole ledger to a new file [to], encrypted under [passphrase].
     *
     * @throws uniffi.mt_ffi.StoreException.Invalid for a passphrase shorter than
     *   [minPassphraseChars] or a file already at [to]; nothing is left at [to] on failure.
     */
    suspend fun backUp(to: File, passphrase: String): BackupSummaryDto = store.backUp(to.absolutePath, passphrase)

    /**
     * Replaces everything in the ledger with the backup at [from]; this phone keeps its own
     * id. All or nothing. [from] must be a copy the app can spare: it is brought up to date
     * in place.
     *
     * @throws uniffi.mt_ffi.StoreException.Unreadable for the wrong passphrase,
     *   [uniffi.mt_ffi.StoreException.Invalid] for a file that is not a backup,
     *   [uniffi.mt_ffi.StoreException.SchemaTooNew] for one from a newer build,
     *   [uniffi.mt_ffi.StoreException.WouldShare] when this phone is in a shared ledger and the
     *   restore would send its members rows they may never have had: ask, then
     *   [restoreSharingUnsent].
     */
    suspend fun restore(from: File, passphrase: String): BackupSummaryDto = store.restore(from.absolutePath, passphrase)

    /**
     * [restore], once the person has agreed that the rows [restore] refused over with
     * [uniffi.mt_ffi.StoreException.WouldShare] go to the members of this phone's shared ledger.
     */
    suspend fun restoreSharingUnsent(from: File, passphrase: String): BackupSummaryDto =
        store.restoreSharingUnsent(from.absolutePath, passphrase)

    // ------------------------------------------------------------- the shared ledger ----
    //
    // Each call that reaches Drive takes an access token for the `drive.file` scope, asked of
    // Google afresh by the caller; nothing here keeps one. Every failure is a
    // [uniffi.mt_ffi.ShareException]; `crates/ffi/src/sharing.rs` says which call throws which.

    /** The shared ledger this phone is in, or null. */
    suspend fun sharedLedger(): SharedLedgerDto? = store.sharedLedger()

    /** Makes a new shared ledger in the signed-in person's Drive and puts this phone in it. */
    suspend fun foundSharedLedger(accessToken: String): SharedLedgerDto = store.foundSharedLedger(accessToken)

    /** The invitation as text for a QR code. It holds the ledger key in the clear: show it, never keep it. */
    suspend fun invitationCode(): String = store.invitationCode()

    /** The invitation sealed under a passphrase made up for it. Takes most of a second. */
    suspend fun sealInvitation(): SealedInvitationDto = store.sealInvitation()

    /** Joins the shared ledger whose invitation code was scanned. */
    suspend fun joinSharedLedger(code: String): SharedLedgerDto = store.joinSharedLedger(code)

    /** Joins from a sealed invitation and the passphrase typed for it. Takes most of a second. */
    suspend fun joinSealedSharedLedger(sealed: ByteArray, passphrase: String): SharedLedgerDto =
        store.joinSealedSharedLedger(sealed, passphrase)

    /** Leaves the shared ledger; the rows stay here and nothing in Drive changes. */
    suspend fun leaveSharedLedger() = store.leaveSharedLedger()

    /** Shares the ledger's Drive folder with the Google account at [email]. */
    suspend fun shareSharedLedger(accessToken: String, email: String) = store.shareSharedLedger(accessToken, email)

    /** Sends this phone's changes and applies every other device's. */
    suspend fun syncSharedLedger(accessToken: String): SyncReportDto = store.syncSharedLedger(accessToken)

    /**
     * Closes the ledger's file once the call running now has finished, then this handle.
     * Use it before deleting the file: [close] lets go of the handle only, and a call still
     * running would keep the file open and later tidy away its log by name. Later calls
     * throw [uniffi.mt_ffi.StoreException.Closed] or [IllegalStateException].
     */
    suspend fun shut() {
        try {
            store.closeLedger()
        } catch (refused: Throwable) {
            // Let go of the handle even if the file would not close: nothing can use it now.
            // A failure doing so is attached, so it never hides why the file would not close.
            runCatching { close() }.exceptionOrNull()?.takeIf { it !== refused }?.let(refused::addSuppressed)
            throw refused
        }
        close()
    }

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

        /** How far back a statement's dates may go. */
        private const val STATEMENT_YEARS_BACK = 20L

        /** The wire spelling of an instant: RFC 3339, UTC, which is what the store reads. */
        private val WIRE: DateTimeFormatter =
            DateTimeFormatter.ISO_INSTANT

        /** Reads what the backup at [file] holds without restoring it; throws as [restore]. */
        suspend fun inspectBackup(file: File, passphrase: String): BackupSummaryDto =
            uniffi.mt_ffi.inspectBackup(file.absolutePath, passphrase)

        /** The fewest characters a backup passphrase may have. */
        fun minPassphraseChars(): Int = uniffi.mt_ffi.minPassphraseChars().toInt()

        /** SQLite's companions to a database file, in the order they are deleted. */
        private val COMPANIONS = listOf("-wal", "-shm", "-journal")

        /**
         * Deletes the ledger at [file] and SQLite's files beside it. [shut] every [Ledger] on
         * it first. The write-ahead log goes before the database: were the process to die
         * between the two, a log left beside a fresh database would be replayed into it.
         * Dying there instead leaves the database as of its last checkpoint, older and still
         * not erased, which deleting again finishes. Files that are not there are fine.
         *
         * @throws java.io.IOException naming the first file that would not delete.
         */
        fun deleteFiles(file: File) {
            for (path in COMPANIONS.map { File(file.path + it) } + file) {
                if (path.exists() && !path.delete()) throw java.io.IOException("could not delete ${path.name}")
            }
        }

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
