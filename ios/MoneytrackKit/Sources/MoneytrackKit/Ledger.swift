import Foundation

/// One person's ledger, open.
///
/// A thin wrapper over the Rust store, and deliberately thin: everything that decides what a
/// number is lives below this, so the same question asked from Android gets the same answer.
/// What is here is what is genuinely the platform's — where the file lives, how the key is
/// kept, and turning a stream of changes into something SwiftUI can watch.
public final class Ledger: @unchecked Sendable {
    let store: Store

    private init(store: Store) {
        self.store = store
    }

    /// Opens the ledger at `url`, encrypted under `key`.
    ///
    /// The key is 32 raw bytes, which `LedgerKey` reads from the Keychain. It is never
    /// written to disk by this layer and never leaves the device.
    public static func open(at url: URL, key: Data) async throws -> Ledger {
        Ledger(store: try await openStore(path: url.path, key: key))
    }

    /// Opens the ledger where the app keeps it, with the key from the Keychain, creating
    /// both on first run.
    public static func openDefault() async throws -> Ledger {
        try await open(at: try defaultURL(), key: try LedgerKey.fromKeychain())
    }

    /// Where the app keeps its ledger: `ledger.db` in Application Support, created if missing.
    public static func defaultURL() throws -> URL {
        let directory = try FileManager.default.url(
            for: .applicationSupportDirectory,
            in: .userDomainMask,
            appropriateFor: nil,
            create: true
        )
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory.appendingPathComponent("ledger.db")
    }

    /// What the backup at `url` holds, read with `passphrase`, without changing anything.
    ///
    /// Throws `StoreError.Unreadable` for a wrong passphrase or a file that is not a backup,
    /// which look the same by design, and `.SchemaTooNew` for one from a newer build.
    public static func inspectBackup(at url: URL, passphrase: String) async throws -> BackupSummaryDto {
        try await MoneytrackKit.inspectBackup(path: url.path, passphrase: passphrase)
    }

    /// The fewest characters a backup passphrase may have, as the store counts them.
    public static var fewestPassphraseCharacters: Int { Int(minPassphraseChars()) }

    /// Erases the ledger at `url`: the file, SQLite's files beside it, then the key.
    ///
    /// `shut()` every open `Ledger` on it first. The file goes before the key: were the app
    /// to die between the two, the next open finds the old key and no file and starts an
    /// empty ledger, which is what was asked for. The other order would leave a file nothing
    /// can open. Forgetting the key is what makes the erase hold: whatever the flash still
    /// keeps of the old file cannot be read without it.
    public static func erase(at url: URL) throws {
        for path in companions.map({ URL(fileURLWithPath: url.path + $0) }) + [url]
        where FileManager.default.fileExists(atPath: path.path) {
            try FileManager.default.removeItem(at: path)
        }
        try LedgerKey.forget()
    }

    /// SQLite's files beside the ledger.
    private static let companions = ["-wal", "-shm", "-journal"]

    /// This installation's id, as carried on every row it writes.
    public var deviceId: String { store.deviceId() }

    /// The revision of the last committed write.
    public var revision: UInt64 { store.revision() }

    /// Opens an account.
    public func openAccount(
        name: String,
        kind: AccountKind,
        currency: String,
        openingMinorUnits: Int64
    ) async throws -> AccountDto {
        try await store.createAccount(
            account: NewAccountDto(
                name: name,
                kind: kind,
                currency: currency,
                openingBalance: MoneyDto(minorUnits: openingMinorUnits, currency: currency)
            )
        )
    }

    /// Every account, in display order.
    public func accounts() async throws -> [AccountDto] {
        try await store.accounts()
    }

    /// Records a transaction. `bookedAt` is the caller's: an entry typed this evening for
    /// yesterday's fare is booked yesterday, and a future-dated pending row is the forecast.
    public func record(
        accountId: String,
        direction: Direction,
        minorUnits: Int64,
        currency: String,
        label: String,
        bookedAt: Date = Date(),
        status: TxStatus = .confirmed,
        source: TxSource = .manual,
        counterparty: String? = nil,
        categoryId: String? = nil
    ) async throws -> TransactionDto {
        try await store.recordTransaction(
            transaction: NewTransactionDto(
                accountId: accountId,
                direction: direction,
                amount: MoneyDto(minorUnits: minorUnits, currency: currency),
                bookedAt: Self.wire.string(from: bookedAt),
                categoryId: categoryId,
                label: label,
                counterparty: counterparty,
                note: nil,
                status: status,
                source: source
            )
        )
    }

    /// Every live row in one account, oldest first.
    public func transactions(in accountId: String) async throws -> [TransactionDto] {
        try await store.transactionsForAccount(accountId: accountId)
    }

    /// What one account holds.
    public func balance(of accountId: String, basis: BalanceBasis = .confirmed) async throws -> MoneyDto {
        try await store.accountBalance(accountId: accountId, basis: basis)
    }

    /// What every account holds, in one pass over the rows.
    public func balances(basis: BalanceBasis = .confirmed) async throws -> [AccountBalanceDto] {
        try await store.accountBalances(basis: basis)
    }

    /// Gives a new ledger its starting categories. Safe on every open: a ledger that has ever
    /// had a category is left alone. Returns whether it wrote any.
    @discardableResult
    public func seedCategories() async throws -> Bool {
        try await store.seedCategories()
    }

    /// Every category, in display order.
    public func categories() async throws -> [CategoryDto] {
        try await store.categories()
    }

    /// Changes a row already written, as `editRequest` checked it; its account stays the
    /// same. The store refuses one side of a move, a balance correction, and a row that changed
    /// since it was opened, each with its reason.
    @discardableResult
    public func editTransaction(_ request: EditRequest) async throws -> TransactionDto {
        try await store.editTransaction(
            transactionId: request.transactionId,
            edit: TransactionEditDto(
                direction: request.direction,
                amount: MoneyDto(minorUnits: request.minorUnits, currency: request.currency),
                bookedAt: Self.wire.string(from: request.bookedAt),
                categoryId: request.categoryId,
                label: request.label,
                counterparty: request.counterparty,
                note: request.note,
                status: request.status,
                expectedUpdatedAt: request.expectedUpdatedAt
            )
        )
    }

    /// Saves `request`, and when the row changed while it was open, reads it again so the sheet
    /// can show that and let the person save over it knowingly. Never throws: every failure
    /// comes back as words, with `fallback` for one the store gave no reason for.
    public func save(_ request: EditRequest, fallback: String) async -> EditOutcome {
        do {
            return .saved(try await editTransaction(request))
        } catch StoreError.Conflict {
            do {
                return .changed(try await transaction(request.transactionId))
            } catch {
                return .refused(entryRefusal(error, fallback))
            }
        } catch {
            return .refused(entryRefusal(error, fallback))
        }
    }

    /// One live row by id. Throws `StoreError.NotFound` once it has been deleted.
    public func transaction(_ transactionId: String) async throws -> TransactionDto {
        try await store.transaction(transactionId: transactionId)
    }

    /// The category the ladder would pick for an entry being typed, and why.
    public func suggestCategory(label: String, counterparty: String?, direction: Direction) async throws -> CategorisationDto {
        try await store.suggestCategory(label: label, counterparty: counterparty, direction: direction)
    }

    /// An account's rows with the balance after each, walked in Rust.
    public func walk(_ account: AccountDto, basis: BalanceBasis = .projected) async throws -> Walked {
        let rows = try await store.transactionsForAccount(accountId: account.id)
        return Walked(rows: rows, walk: try walkBalance(account: account, transactions: rows, basis: basis))
    }

    /// Marks a planned row as paid or received.
    @discardableResult
    public func markHappened(transactionId: String) async throws -> TransactionDto {
        try await store.markHappened(transactionId: transactionId)
    }

    /// Writes the rows repeating series owe up to `today`. Run on every open.
    @discardableResult
    public func topUp(today: Date, calendar: Calendar = .current) async throws -> TopUpDto {
        try await store.topUp(today: Self.day(today, calendar))
    }

    /// Each account's balance from `from` over the next `days`, with its low point.
    public func outlook(from: Date, days: Int) async throws -> [OutlookDto] {
        try await store.outlook(from: Self.wire.string(from: from), days: UInt16(clamping: days))
    }

    /// The outlook with `whatIfs` applied to the planned rows first. Nothing is written.
    public func outlook(from: Date, days: Int, whatIfs: [WhatIfDto]) async throws -> [OutlookDto] {
        try await store.outlookWhatIf(
            from: Self.wire.string(from: from),
            days: UInt16(clamping: days),
            whatIfs: whatIfs
        )
    }

    /// What-ifs worth offering over the window, at most one of each kind.
    public func whatIfSuggestions(from: Date, days: Int) async throws -> [WhatIfSuggestionDto] {
        try await store.whatIfSuggestions(from: Self.wire.string(from: from), days: UInt16(clamping: days))
    }

    /// Moves money between two of the person's own accounts; returns both sides, the side
    /// leaving first. Neither is written if one is refused.
    @discardableResult
    public func recordTransfer(
        from fromAccountId: String,
        to toAccountId: String,
        minorUnits: Int64,
        currency: String,
        label: String,
        bookedAt: Date = Date(),
        status: TxStatus = .confirmed
    ) async throws -> [TransactionDto] {
        try await store.recordTransfer(
            transfer: NewTransferDto(
                fromAccountId: fromAccountId,
                toAccountId: toAccountId,
                amount: MoneyDto(minorUnits: minorUnits, currency: currency),
                bookedAt: Self.wire.string(from: bookedAt),
                label: label,
                note: nil,
                status: status
            )
        )
    }

    /// Removes both sides of a transfer.
    public func deleteTransfer(_ transferId: String) async throws {
        try await store.deleteTransfer(transferId: transferId)
    }

    /// Marks both sides of a planned transfer as having happened.
    public func settleTransfer(_ transferId: String) async throws {
        try await store.settleTransfer(transferId: transferId)
    }

    /// Every budget as it stands on `today`, and where planned rows take it.
    public func budgetViews(today: Date, calendar: Calendar = .current) async throws -> [BudgetViewDto] {
        let first = calendar.date(byAdding: .year, value: -1, to: today) ?? today
        let last = calendar.date(byAdding: .year, value: 1, to: today) ?? today
        return try await store.budgetViews(
            today: Self.day(today, calendar),
            zone: ZoneTable.make(timeZone: calendar.timeZone, from: first, through: last)
        )
    }

    /// Sets a budget from the start of the period `today` falls in.
    @discardableResult
    public func createBudget(
        categoryId: String?,
        period: BudgetPeriod,
        cap: MoneyDto,
        warnAtBps: Int,
        today: Date,
        calendar: Calendar = .current
    ) async throws -> BudgetDto {
        try await store.createBudget(
            budget: NewBudgetDto(categoryId: categoryId, period: period, cap: cap, warnAtBps: UInt16(clamping: warnAtBps)),
            today: Self.day(today, calendar)
        )
    }

    /// Changes a budget's limit and warning from this period on; earlier periods keep theirs.
    @discardableResult
    public func changeBudget(_ budgetId: String, cap: MoneyDto, warnAtBps: Int, today: Date, calendar: Calendar = .current) async throws -> BudgetDto {
        try await store.changeBudget(budgetId: budgetId, cap: cap, warnAtBps: UInt16(clamping: warnAtBps), today: Self.day(today, calendar))
    }

    /// Removes a budget.
    public func deleteBudget(_ budgetId: String) async throws {
        try await store.deleteBudget(budgetId: budgetId)
    }

    /// Starts a repeating series and writes its planned rows for the year ahead.
    @discardableResult
    public func createRecurring(_ series: NewRecurringDto, today: Date, calendar: Calendar = .current) async throws -> RecurringRuleDto {
        try await store.createRecurring(series: series, today: Self.day(today, calendar))
    }

    /// Stops a series; its planned rows still to come are removed. Returns how many.
    @discardableResult
    public func stopRecurring(_ recurringId: String) async throws -> UInt32 {
        try await store.stopRecurring(recurringId: recurringId)
    }

    /// Adds a category, at the top level or inside `parentId`, of the same kind.
    @discardableResult
    public func createCategory(name: String, kind: CategoryKind, parentId: String?) async throws -> CategoryDto {
        try await store.createCategory(category: NewCategoryDto(name: name, kind: kind, parentId: parentId))
    }

    /// Renames a category; nothing else about it changes.
    @discardableResult
    public func renameCategory(_ categoryId: String, name: String) async throws -> CategoryDto {
        try await store.renameCategory(categoryId: categoryId, name: name)
    }

    /// Deletes a category, moving its rows, repeating payments and rules to `moveTo`, or to
    /// no category, in which case its rules go too.
    public func deleteCategory(_ categoryId: String, moveTo: String?) async throws {
        try await store.deleteCategory(categoryId: categoryId, moveTo: moveTo)
    }

    /// The first rows of a CSV statement split into cells, and the account's saved mapping.
    public func previewCsv(accountId: String, content: Data, delimiter: CsvDelimiter? = nil) async throws -> CsvPreviewDto {
        try await store.previewCsv(accountId: accountId, content: content, delimiter: delimiter)
    }

    /// Reads a statement into the waiting lines, each new line with a proposed category. A
    /// CSV file needs `mapping`; an OFX file must not have one. Each date becomes the start of
    /// that day in `calendar`'s zone; the zone table covers twenty years back to a year ahead.
    public func importStatement(
        accountId: String,
        fileName: String?,
        format: StatementFormat,
        content: Data,
        mapping: CsvMappingDto?,
        today: Date,
        calendar: Calendar = .current
    ) async throws -> ImportedDto {
        let first = calendar.date(byAdding: .year, value: -Self.statementYearsBack, to: today) ?? today
        let last = calendar.date(byAdding: .year, value: 1, to: today) ?? today
        return try await store.importStatement(
            accountId: accountId,
            fileName: fileName,
            format: format,
            content: content,
            mapping: mapping,
            zone: ZoneTable.make(timeZone: calendar.timeZone, from: first, through: last)
        )
    }

    /// How far back a statement's dates may go: wider than any statement a bank exports.
    static let statementYearsBack = 20

    /// Every repeating series with the account it pays from and its next date.
    public func recurringViews(today: Date, calendar: Calendar = .current) async throws -> [RecurringViewDto] {
        try await store.recurringViews(today: Self.day(today, calendar))
    }

    /// The oldest lines waiting for a check, each with the rows it might duplicate.
    public func inbox() async throws -> InboxDto {
        try await store.inbox()
    }

    /// Accepts lines into the ledger, all or none.
    @discardableResult
    public func acceptLines(_ lines: [AcceptanceDto]) async throws -> [TransactionDto] {
        try await store.acceptLines(lines: lines)
    }

    /// Removes a waiting line for good.
    public func rejectLine(_ lineId: String) async throws {
        try await store.rejectLine(lineId: lineId)
    }

    /// Settles a waiting line as the same event as an existing row, marking that row as
    /// happened if it was planned.
    public func mergeLine(_ lineId: String, into transactionId: String) async throws {
        try await store.mergeLine(lineId: lineId, transactionId: transactionId)
    }

    /// How many lines wait, in all and per account.
    public func inboxCount() async throws -> InboxCountDto {
        try await store.inboxCount()
    }

    /// Corrects an account to what was counted in it at `at`: one confirmed adjustment row if
    /// the count differs from the confirmed balance, nothing if it agrees.
    public func reconcile(accountId: String, counted: MoneyDto, at: Date = Date()) async throws -> ReconciledDto {
        try await store.reconcile(accountId: accountId, counted: counted, at: Self.wire.string(from: at))
    }

    /// Deletes a row, keeping a tombstone for sync. Undoes a count's adjustment.
    public func deleteTransaction(_ transactionId: String) async throws {
        try await store.deleteTransaction(transactionId: transactionId)
    }

    /// Files every row in `transactionIds` under `categoryId`, or under none, and learns
    /// `remember` as a rule for future rows. Returns how many rows changed.
    @discardableResult
    public func fileMany(_ transactionIds: [String], under categoryId: String?, remember: LessonDto?) async throws -> Int {
        Int(try await store.fileMany(transactionIds: transactionIds, categoryId: categoryId, remember: remember))
    }

    /// Every row filed under no category, oldest first, transfers left out.
    public func uncategorised() async throws -> [TransactionDto] {
        try await store.uncategorised()
    }

    // MARK: Insights and reports

    /// Money in and out for `months` months ending with the month `until` falls in, one per
    /// currency held, counting what has happened. Every figure, scale and bar height is Rust's.
    public func trend(until: Date, months: Int, calendar: Calendar = .current) async throws -> [TrendDto] {
        let month = Self.month(until, calendar)
        let first = calendar.date(byAdding: .month, value: -(months - 1), to: month.first) ?? month.first
        return try await store.trend(
            untilYear: month.year, untilMonth: month.number, months: UInt8(clamping: months),
            zone: ZoneTable.make(timeZone: calendar.timeZone, from: first, through: month.last)
        )
    }

    /// The month `date` falls in, spent day by day, one per currency held.
    public func daily(month date: Date, calendar: Calendar = .current) async throws -> [DailyDto] {
        let month = Self.month(date, calendar)
        return try await store.daily(
            year: month.year, month: month.number,
            zone: ZoneTable.make(timeZone: calendar.timeZone, from: month.first, through: month.last)
        )
    }

    /// The month `date` falls in, money in and out by category, one per currency held.
    public func breakdown(month date: Date, basis: BalanceBasis = .confirmed, calendar: Calendar = .current) async throws -> [BreakdownDto] {
        let month = Self.month(date, calendar)
        return try await store.breakdown(
            year: month.year, month: month.number, basis: basis,
            zone: ZoneTable.make(timeZone: calendar.timeZone, from: month.first, through: month.last)
        )
    }

    /// The report on the days `first` to `last`, both inclusive: every row that happened, one
    /// section per currency. Rust refuses an end before the start or a span over a year.
    public func report(from first: Date, through last: Date, calendar: Calendar = .current) async throws -> ReportDto {
        try await store.report(
            startsOn: Self.day(first, calendar), endsOn: Self.day(last, calendar),
            zone: ZoneTable.make(timeZone: calendar.timeZone, from: first, through: last)
        )
    }

    /// The same report as a CSV file's text, header first, made safe to open in a spreadsheet.
    public func reportCsv(from first: Date, through last: Date, calendar: Calendar = .current) async throws -> String {
        try await store.reportCsv(
            startsOn: Self.day(first, calendar), endsOn: Self.day(last, calendar),
            zone: ZoneTable.make(timeZone: calendar.timeZone, from: first, through: last)
        )
    }

    // MARK: Backups

    /// Writes the whole ledger to a new file at `url`, encrypted under `passphrase`.
    ///
    /// Throws `StoreError.Invalid` for a passphrase shorter than `minPassphraseChars()` or a
    /// file already at `url`; nothing is left at `url` on failure.
    public func backUp(to url: URL, passphrase: String) async throws -> BackupSummaryDto {
        try await store.backUp(path: url.path, passphrase: passphrase)
    }

    /// Replaces everything in the ledger with the backup at `url`; this phone keeps its own
    /// id. All or nothing. The file must be a copy the app can spare: it is brought up to
    /// date in place.
    ///
    /// Throws `StoreError.Unreadable` for the wrong passphrase, `.Invalid` for a file that is
    /// not a backup, `.SchemaTooNew` for one from a newer build, and `.WouldShare` when this
    /// phone is in a shared ledger and the restore would send its members rows they may never
    /// have had: ask, then `restoreSharingUnsent`. `.RestoredNotShown` means it went through.
    public func restore(from url: URL, passphrase: String) async throws -> BackupSummaryDto {
        try await store.restore(path: url.path, passphrase: passphrase)
    }

    /// `restore`, once the person has agreed that the rows it refused over with
    /// `StoreError.WouldShare` go to the members of this phone's shared ledger.
    public func restoreSharingUnsent(from url: URL, passphrase: String) async throws -> BackupSummaryDto {
        try await store.restoreSharingUnsent(path: url.path, passphrase: passphrase)
    }

    /// Closes the ledger's file once the call running now has finished. Use it before
    /// deleting the file; later calls throw `StoreError.Closed`.
    public func shut() async throws {
        try await store.closeLedger()
    }

    /// The calendar month `date` falls in: its year and number, and its first and last days.
    static func month(_ date: Date, _ calendar: Calendar) -> (year: Int32, number: UInt8, first: Date, last: Date) {
        let parts = calendar.dateComponents([.year, .month], from: date)
        let first = calendar.date(from: parts) ?? date
        let last = calendar.date(byAdding: DateComponents(month: 1, day: -1), to: first) ?? first
        return (Int32(parts.year ?? 0), UInt8(parts.month ?? 1), first, last)
    }

    /// Reads what a person typed as an amount, in Rust: strict, never rounded.
    public static func parse(amount: String, currency: String) throws -> MoneyDto {
        try parseAmount(input: amount, currency: currency)
    }

    /// `2026-12-06`: a calendar day in `calendar`'s zone, as the store reads days.
    static func day(_ date: Date, _ calendar: Calendar) -> String {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0)
    }

    /// Writes, as they commit.
    ///
    /// This is what replaces drift's live queries on this platform: a screen awaits the
    /// stream and re-runs the queries the change touched. The sequence ends when the task
    /// holding it is cancelled, which also unsubscribes.
    public func changes() -> AsyncStream<ChangeDto> {
        AsyncStream { continuation in
            let observer = StreamObserver(continuation: continuation)
            do {
                let subscription = try store.subscribe(observer: observer)
                continuation.onTermination = { [store] _ in
                    try? store.unsubscribe(subscription: subscription)
                }
            } catch {
                // Subscribing fails only if the store's lock is poisoned, which means a
                // database thread has already failed. Finishing the stream is the honest
                // answer: there will be no changes, rather than changes nobody hears.
                continuation.finish()
            }
        }
    }

    /// The wire spelling of an instant: RFC 3339, UTC, which is what the store reads.
    static let wire: ISO8601DateFormatter = {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        formatter.timeZone = TimeZone(identifier: "UTC")
        return formatter
    }()
}

/// An account's rows and the balance walk Rust made of them.
public struct Walked: Sendable {
    public let rows: [TransactionDto]
    public let walk: WalkDto
}

/// Hands each change to an `AsyncStream`.
private final class StreamObserver: ChangeObserver, @unchecked Sendable {
    private let continuation: AsyncStream<ChangeDto>.Continuation

    init(continuation: AsyncStream<ChangeDto>.Continuation) {
        self.continuation = continuation
    }

    func changed(change: ChangeDto) {
        continuation.yield(change)
    }
}

extension MoneyDto {
    /// The amount as the currency's own number of decimal places, formatted in Rust.
    ///
    /// Where the decimal point goes is a property of the currency — two places for the
    /// cedi, none for the CFA franc — and the registry that knows it is in `mt-core`. A
    /// screen that divides by a hundred in Swift is right until the first West African row
    /// arrives, and then quietly wrong by a factor of a hundred.
    public var plainText: String {
        (try? formatAmount(amount: self)) ?? "—"
    }
}
