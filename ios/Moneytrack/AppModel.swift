import MoneytrackKit
import Observation
import SwiftUI
import os

/// The open ledger and everything the screens read from it, re-read whenever a write commits.
///
/// No screen decides anything: every figure, list and wording comes from `mt-core` through
/// `MoneytrackKit`, the same calls Android makes.
@MainActor
@Observable
final class AppModel {
    enum Phase {
        case opening
        case open
        case failed(String)
    }

    private(set) var phase: Phase = .opening
    private(set) var accounts: [AccountDto] = []
    private(set) var categories: [CategoryDto] = []
    private(set) var board: Board?
    /// Every row the board was drawn from, by id, so a tapped row opens as it is stored.
    private(set) var rowsById: [String: TransactionDto] = [:]
    private(set) var waiting: [InboxLineDto] = []
    private(set) var budgetSummary: BudgetsSummary?
    private(set) var budgetList: [BudgetCard] = []
    /// Every budget as the store reads it, for changing or removing one.
    private(set) var budgetViews: [BudgetViewDto] = []
    /// Every repeating series, with its account and next date.
    private(set) var recurring: [RecurringViewDto] = []
    private(set) var walk: OutlookWalk?
    /// Planned rows inside Outlook's range, soonest first.
    private(set) var plannedAhead: [OutlookPointDto] = []
    /// What-ifs worth offering in Outlook's range and scope.
    private(set) var whatIfs: [WhatIfLine] = []
    /// The what-ifs switched on, by line id. They change only Outlook's walk.
    var whatIfsOn: Set<String> = [] {
        didSet { if oldValue != whatIfsOn { Task { await refreshWalk() } } }
    }
    /// Rows checked since this scope was last shown: their thread weaves in.
    private(set) var weaving: Set<String> = []
    /// Goes up after every reload: a screen with reads of its own re-reads on
    /// `.task(id: model.revision)`, so it follows every write as the shared figures do.
    private(set) var revision = 0
    /// Something the person should be told once, such as a write that did not save.
    var notice: String?
    /// The waiting line open in the check sheet.
    var checking: InboxLineDto?
    /// Every account, or one.
    var scope: LedgerScope = .all {
        didSet { if oldValue != scope { Task { await reload() } } }
    }

    /// How far ahead Outlook looks, one of `outlookRanges`.
    var outlookDays = 30 {
        didSet { if oldValue != outlookDays { Task { await reload() } } }
    }

    private(set) var ledger: Ledger?
    /// The shared ledger, once the ledger is open; `nil` in a build without Google settings,
    /// where the screen says sharing is not set up.
    private(set) var sharing: SharingModel?
    /// Google's sign-in, kept for the whole launch so a restored sign-in is reused.
    private let google = GoogleSignInAccess()
    /// The build's Google settings, or `nil` when it had no `.env` (`docs/google-setup.md`).
    static let googleSettings = GoogleSettings(info: Bundle.main.infoDictionary)
    private var shownChecked: [LedgerScope: Set<String>] = [:]
    private var watching: Task<Void, Never>?
    let words = DateWords()

    /// The one account in scope, or nil across every account.
    var account: AccountDto? {
        guard case .account(let id) = scope else { return nil }
        return accounts.first { $0.id == id }
    }

    /// The account a new entry is written to unless the person picks another.
    var defaultAccount: AccountDto? { account ?? accounts.first }
    var waitingCount: Int { waiting.count }

    func accountName(_ id: String?) -> String? { accounts.first { $0.id == id }?.name }

    /// Each currency an account is held in, in account order: what a budget can be set in.
    var currencies: [String] {
        var seen = Set<String>()
        return accounts.map(\.currency).filter { seen.insert($0).inserted }
    }

    /// Opens the ledger, seeds its starting categories, writes what repeating series owe,
    /// then reads everything and starts watching for writes.
    func start() async {
        do {
            let opened = try await Ledger.openDefault()
            try await opened.seedCategories()
            #if DEBUG
            // Launch with `-seedSample YES` to fill an empty ledger with sample money.
            if UserDefaults.standard.bool(forKey: "seedSample") {
                try await opened.seedSampleIfEmpty()
            }
            #endif
            try await opened.topUp(today: Date())
            ledger = opened
            sharing = Self.googleSettings.map { settings in
                SharingModel(store: opened.sharing, google: google, settings: settings) { operation, detail in
                    // The detail may quote a row a person typed, so it stays private.
                    Self.sharingLog.error("\(operation, privacy: .public) failed: \(detail, privacy: .private)")
                }
            }
            await reload()
            phase = .open
            watch(opened)
            await startSharing()
        } catch {
            phase = .failed("The ledger could not be opened. Nothing in it has changed. (\(error.localizedDescription))")
        }
    }

    private func watch(_ ledger: Ledger) {
        watching?.cancel()
        watching = Task { [weak self] in
            for await change in ledger.changes() {
                await self?.reload()
                self?.sharing?.noteChange(change)
            }
        }
    }

    /// Brings back the last Google sign-in, then reads the shared ledger and syncs it once,
    /// silently, as the app opens.
    private func startSharing() async {
        guard let sharing else { return }
        await google.restore()
        await sharing.refresh()
        await sharing.syncAutomatically()
    }

    /// Where sharing failures are recorded for whoever debugs them.
    nonisolated private static let sharingLog = Logger(subsystem: "gh.moneytrack.app", category: "sharing")

    /// Re-reads every screen's figures. A failed read keeps what was shown and says so.
    func reload() async {
        guard let ledger else { return }
        // A restore can take this phone out of its shared ledger; the status follows.
        await sharing?.refresh()
        do {
            let now = Date()
            accounts = try await ledger.accounts()
            categories = try await ledger.categories()
            if case .account(let id) = scope, !accounts.contains(where: { $0.id == id }) { scope = .all }
            let views = try await ledger.budgetViews(today: now)
            budgetSummary = budgetsSummary(views, today: now, words: words)
            budgetList = budgetCards(views, today: now, calendar: words.calendar)
            budgetViews = views
            let outlooks = try await ledger.outlook(from: now, days: outlookDays).filter(isInScope)
            plannedAhead = outlooks.flatMap(\.points)
                .sorted { instant($0.transaction.bookedAt) < instant($1.transaction.bookedAt) }
            let suggestions = try await ledger.whatIfSuggestions(from: now, days: outlookDays)
            whatIfs = whatIfLines(suggestions, categories: categories, now: now, words: words)
                .filter { scope == .all || whatIfAccount($0) == account?.id }
            let offered = Set(whatIfs.map(\.id))
            if !whatIfsOn.isSubset(of: offered) { whatIfsOn.formIntersection(offered) }
            #if DEBUG
            // Debug launch flag `-whatIfsOn YES`: every what-if on, to check the walk redraws.
            if UserDefaults.standard.bool(forKey: "whatIfsOn"), whatIfsOn.isEmpty { whatIfsOn = offered }
            #endif
            walk = try await walkWithWhatIfs(ledger, now: now, base: outlooks)
            let inbox = try await ledger.inbox()
            waiting = inbox.lines.filter { scope == .all || $0.candidate.accountId == nil || $0.candidate.accountId == account?.id }
            recurring = try await ledger.recurringViews(today: now)
            let rules = recurring.map(\.rule)
            var inputs: [BoardInput] = []
            for account in accounts {
                inputs.append(BoardInput(account: account,
                                         rows: try await ledger.transactions(in: account.id),
                                         balance: try await ledger.balance(of: account.id)))
            }
            rowsById = Dictionary(inputs.flatMap(\.rows).map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            let fresh = MoneytrackKit.board(scope: scope, inputs: inputs, categories: categories, rules: rules, now: now, words: words)
            weaving = shownChecked[scope].map { fresh.checkedIds.subtracting($0) } ?? []
            shownChecked[scope] = fresh.checkedIds
            board = fresh
        } catch {
            notice = "The ledger could not be read just now. Nothing in it has changed."
        }
        revision += 1
    }

    /// Re-draws Outlook's walk after a what-if switch changes; the planned list stays as the
    /// ledger has it.
    private func refreshWalk() async {
        guard let ledger else { return }
        do {
            walk = try await walkWithWhatIfs(ledger, now: Date(), base: nil)
        } catch {
            notice = "That what-if could not be worked out. Your ledger has not changed."
        }
    }

    /// The walk with the switched-on what-ifs applied, or `base` as it is when none are on.
    private func walkWithWhatIfs(_ ledger: Ledger, now: Date, base: [OutlookDto]?) async throws -> OutlookWalk? {
        let chosen = whatIfs.filter { whatIfsOn.contains($0.id) }.map(\.whatIf)
        if chosen.isEmpty, let base { return outlookWalk(base) }
        let outlooks = chosen.isEmpty
            ? try await ledger.outlook(from: now, days: outlookDays)
            : try await ledger.outlook(from: now, days: outlookDays, whatIfs: chosen)
        return outlookWalk(outlooks.filter(isInScope))
    }

    private func isInScope(_ outlook: OutlookDto) -> Bool {
        scope == .all || outlook.account.id == account?.id
    }

    private func whatIfAccount(_ line: WhatIfLine) -> String? {
        switch line.whatIf {
        case .spendLess(let accountId, _): return accountId
        case .skip(let id), .shift(let id, _): return plannedAhead.first { $0.transaction.id == id }?.transaction.accountId
        }
    }

    func setWhatIf(_ id: String, isOn: Bool) {
        if isOn { whatIfsOn.insert(id) } else { whatIfsOn.remove(id) }
    }

    // MARK: Backups and erasing

    /// Where the day of the last backup saved from this phone is kept. Not secret, and not money.
    static let lastBackupKey = "lastBackupAt"

    /// When a backup was last saved from this phone, or nil if never.
    private(set) var lastBackup: Date? = {
        let seconds = UserDefaults.standard.double(forKey: AppModel.lastBackupKey)
        return seconds > 0 ? Date(timeIntervalSince1970: seconds) : nil
    }()

    /// Remembers that a backup was saved at `date`, for the nudge in You.
    func recordBackup(at date: Date) {
        lastBackup = date
        UserDefaults.standard.set(date.timeIntervalSince1970, forKey: Self.lastBackupKey)
    }

    /// Erases everything on this phone, then opens a fresh, empty ledger whether or not the
    /// erase finished. Returns what to tell the person if it stopped part way, or nil.
    ///
    /// The ledger is shut first, which waits for any call still running; deleting a file a
    /// call still holds would leave it to tidy away its log by name later.
    func eraseEverything() async -> String? {
        watching?.cancel()
        watching = nil
        // Nothing about sharing outlives the ledger: not the picked folders, the last sync, or
        // the Google sign-in.
        sharing?.forgetEverything()
        SharingMemory().clear()
        google.signOut()
        sharing = nil
        let closing = ledger
        ledger = nil
        phase = .opening
        var problem: String?
        do {
            try await closing?.shut()
            try Ledger.erase(at: try Ledger.defaultURL())
            lastBackup = nil
            UserDefaults.standard.removeObject(forKey: Self.lastBackupKey)
        } catch {
            problem = Self.eraseFailed
        }
        shownChecked = [:]
        whatIfsOn = []
        scope = .all
        await start()
        return problem
    }

    static let eraseFailed = "Not everything was erased. Try again."

    /// Runs a write; the change stream re-reads afterwards. A failure becomes a notice.
    /// Runs a write and turns a failure into a notice: the store's own reason when it refused,
    /// otherwise `failure`. Either way the error is logged with `operation`, which names what
    /// broke and the ids it touched, or with `failure` when there is no more to say.
    func write(_ failure: String, operation: String? = nil, _ body: @escaping (Ledger) async throws -> Void) {
        guard let ledger else { return }
        Task {
            do {
                try await body(ledger)
            } catch {
                // The error may quote a name a person typed, so it stays private in the log.
                Self.log.error("\(operation ?? failure, privacy: .public) failed: \(String(describing: error), privacy: .private)")
                notice = refusalOr(error, failure)
            }
        }
    }

    /// Where failed writes are recorded for whoever debugs them.
    private static let log = Logger(subsystem: "gh.moneytrack.app", category: "writes")

    func accept(_ line: InboxLineDto, categoryId: String?) {
        write("That line was not added. Try again.") {
            try await $0.acceptLines([AcceptanceDto(lineId: line.id, categoryId: categoryId)])
        }
    }

    func reject(_ line: InboxLineDto) {
        write("That line was not removed. Try again.") { try await $0.rejectLine(line.id) }
    }

    /// Settles a waiting line as the same event as a ledger row; nothing new is written.
    func merge(_ line: InboxLineDto, into rowId: String) {
        write("That line was not matched. Try again.") { try await $0.mergeLine(line.id, into: rowId) }
    }

    /// Marks a planned row as happened; a planned move settles both its sides.
    func markHappened(_ row: BoardRow) {
        if let transferId = row.transferId {
            write("That move was not marked as made. Try again.") { try await $0.settleTransfer(transferId) }
        } else {
            write("That was not marked as happened. Try again.") { try await $0.markHappened(transactionId: row.id) }
        }
    }

    /// Deletes one ordinary row. Moves and corrections have their own ways out.
    func deleteRow(_ rowId: String) {
        write("That entry was not deleted. Try again.", operation: "delete row \(rowId)") { try await $0.deleteTransaction(rowId) }
    }

    /// Takes back a balance correction; the balance returns to what the ledger said before.
    func undoCorrection(_ rowId: String) {
        write("That correction was not undone. Try again.", operation: "undo balance correction \(rowId)") { try await $0.deleteTransaction(rowId) }
    }

    /// Removes both sides of a move.
    func deleteMove(_ transferId: String) {
        write("That move was not deleted. Try again.") { try await $0.deleteTransfer(transferId) }
    }

    func categoryName(_ id: String?) -> String? {
        guard let id, let category = categories.first(where: { $0.id == id }) else { return nil }
        return fullName(category, Dictionary(categories.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a }))
    }
}
