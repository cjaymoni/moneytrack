import Foundation

// What the iPhone screens say, laid out as `design/mobile/iphone` draws them: one ledger across
// every account or one, budgets led by what is left, and the outlook's lowest point. Every
// figure is integer minor units from `mt-core`; the only arithmetic here is adding balances
// and amounts of one currency together, which the design's totals need and Rust does not
// offer.

// MARK: - Figures

/// How a currency is printed beside a figure: `GH₵` for cedis, the ISO code otherwise.
public func currencyMark(_ code: String) -> String { code == "GHS" ? "GH₵" : code }

/// A Bodoni figure split the way the design sets it: the whole part large, the pesewas at
/// about half size, the minus in the interface face.
public struct FigureParts: Equatable, Sendable {
    public let isNegative: Bool
    /// Grouped whole units without a sign: `2,418`.
    public let whole: String
    /// The decimal point and what follows, or empty: `.60`.
    public let decimals: String
}

/// Splits a rendered amount such as `−2,418.60` into its parts.
public func figureParts(_ text: String) -> FigureParts {
    var body = Substring(text)
    var isNegative = false
    if body.hasPrefix(minusSign) || body.hasPrefix("-") {
        isNegative = true
        body = body.dropFirst()
    }
    guard let point = body.firstIndex(of: ".") else {
        return FigureParts(isNegative: isNegative, whole: String(body), decimals: "")
    }
    return FigureParts(isNegative: isNegative, whole: String(body[..<point]), decimals: String(body[point...]))
}

/// An amount rounded to whole units, half away from zero, grouped: `431`, `−46`, `2,050`.
/// Budgets speak in whole cedis, as the design does; the pesewas stay in the ledger.
public func wholeText(_ money: MoneyDto) -> String {
    let plain = money.plainText
    let fractionDigits = plain.split(separator: ".", omittingEmptySubsequences: false).dropFirst().first?.count ?? 0
    var unit: Int64 = 1
    for _ in 0..<fractionDigits { unit *= 10 }
    let magnitude = money.minorUnits.magnitude
    let rounded = (magnitude + UInt64(unit / 2)) / UInt64(unit)
    let text = grouped(String(rounded))
    return money.minorUnits < 0 && rounded > 0 ? minusSign + text : text
}

/// `+4,200.00` for money in, `−184.20` for money out, plain for nothing.
func signedTotal(_ minorUnits: Int64, currency: String) -> String {
    let text = balanceText(MoneyDto(minorUnits: minorUnits, currency: currency))
    return minorUnits > 0 ? "+" + text : text
}

// MARK: - The ledger

/// Which accounts the ledger shows.
public enum LedgerScope: Hashable, Sendable {
    case all
    case account(String)
}

/// One account's rows as the ledger needs them.
public struct BoardInput: Sendable {
    public let account: AccountDto
    public let rows: [TransactionDto]
    public let balance: MoneyDto

    public init(account: AccountDto, rows: [TransactionDto], balance: MoneyDto) {
        self.account = account
        self.rows = rows
        self.balance = balance
    }
}

/// One account in the strip under the balance.
public struct SerialEntry: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let balance: String
}

/// The green field: the balance, today's date and, across every account, each one's share.
public struct BoardHeader: Equatable, Sendable {
    public let currency: String
    public let balance: String
    public let date: String
    public let serial: [SerialEntry]
}

/// One row of the ledger.
public struct BoardRow: Identifiable, Equatable, Sendable {
    public let id: String
    public let label: String
    /// Account, category or repetition and day, joined with ` · `; the proof word is apart.
    public let sub: String
    /// The word printed after `sub`: `Checked` in gold, `By hand` quietly. Nil on a planned row.
    public let proof: RowMark?
    public let amount: String
    public let isIncome: Bool
    public let isPlanned: Bool
    /// Planned, with its day already gone: it can be marked as happened.
    public let isDue: Bool
    public let categoryId: String?
    public let thread: ThreadMark
    /// The move this row is one side of, or nil. A move is settled and deleted as a pair, and
    /// never filed under a category.
    public let transferId: String?

    /// What the button on a due row says.
    public var settleLabel: String {
        if transferId != nil { return "Mark as moved" }
        return isIncome ? "Mark as received" : "Mark as paid"
    }
}

/// A past day: its head, what it came to, and its rows, newest first.
public struct BoardDay: Identifiable, Equatable, Sendable {
    public let id: String
    public let title: String
    /// What the day's spending and income came to, or `not counted` when it held only moves
    /// between accounts.
    public let total: String
    public let rows: [BoardRow]
}

/// The whole ledger: newest day first, the TODAY rule, then what is planned, soonest first.
public struct Board: Equatable, Sendable {
    public let header: BoardHeader
    public let days: [BoardDay]
    public let planned: [BoardRow]
    /// Planned rows past the window, counted rather than listed.
    public let beyond: Int

    public var isEmpty: Bool { days.isEmpty && planned.isEmpty && beyond == 0 }

    /// The ids of every row wearing the gold thread.
    public var checkedIds: Set<String> {
        Set((days.flatMap(\.rows) + planned).filter { $0.thread == .checked }.map(\.id))
    }
}

/// `every month`, `every 2 weeks`: how often a series repeats.
public func recurrenceWords(_ freq: RecurrenceFreq, interval: UInt16) -> String {
    let unit: String
    switch freq {
    case .daily: unit = "day"
    case .weekly: unit = "week"
    case .monthly: unit = "month"
    case .yearly: unit = "year"
    }
    return interval <= 1 ? "every \(unit)" : "every \(interval) \(unit)s"
}

/// The currency that appears most often in `codes`, the earliest on a tie; nil for none.
func leadingCurrency(_ codes: [String]) -> String? {
    var counts: [String: Int] = [:]
    for code in codes { counts[code, default: 0] += 1 }
    guard let most = counts.values.max() else { return nil }
    return codes.first { counts[$0] == most }
}

/// Arranges every row of the accounts in `scope` as the design's ledger.
///
/// Across every account a transfer shows once, as a move between accounts; within one
/// account each leg shows as money in or out of it. Day totals leave transfers out, since
/// moving money is neither spending nor income, and are left blank on a day that mixes
/// currencies rather than adding cedis to dollars.
/// - Parameters:
///   - rules: every repeating series, to say how often a planned row repeats.
///   - now: the reader's now; rows after it are planned, rows on or before it are history.
public func board(
    scope: LedgerScope,
    inputs: [BoardInput],
    categories: [CategoryDto],
    rules: [RecurringRuleDto],
    now: Date,
    words: DateWords
) -> Board {
    let shown = inputs.filter { input in
        if case .account(let id) = scope { return input.account.id == id }
        return true
    }
    let isAll = scope == .all
    let header = boardHeader(shown: shown, isAll: isAll, now: now, words: words)
    let accountName = Dictionary(inputs.map { ($0.account.id, $0.account.name) }, uniquingKeysWith: { first, _ in first })
    let byId = Dictionary(categories.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    let ruleById = Dictionary(rules.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    let horizon = now.addingTimeInterval(TimeInterval(ledgerAheadDays) * 24 * 60 * 60)

    var seenTransfers = Set<String>()
    var pastRows: [(at: Date, tx: TransactionDto, row: BoardRow)] = []
    var planned: [(at: Date, row: BoardRow)] = []
    var beyond = 0
    for tx in shown.flatMap(\.rows) {
        if isAll, let transfer = tx.transferId {
            // One row per move: the leg leaving an account speaks for both.
            guard !seenTransfers.contains(transfer), tx.direction == .out else { continue }
            seenTransfers.insert(transfer)
        }
        let at = instant(tx.bookedAt)
        let isPlanned = tx.status == .pending
        var parts: [String] = []
        if isAll { parts.append(accountName[tx.accountId] ?? "Account") }
        let isMove = tx.transferId != nil
        if isPlanned {
            if let rule = tx.recurringId.flatMap({ ruleById[$0] }) {
                parts.append(recurrenceWords(rule.freq, interval: rule.interval))
            } else {
                parts.append("planned")
            }
            parts.append(words.short(at))
        } else if isMove {
            parts = ["Transfer between your accounts"]
        } else {
            parts.append(tx.categoryId.flatMap { byId[$0] }.map { fullName($0, byId) } ?? "No category")
        }
        let mark = isPlanned ? nil : RowMark.of(tx.source)
        let thread: ThreadMark = isPlanned ? .planned : (mark?.isStamp == true ? .checked : .byHand)
        let row = BoardRow(
            id: tx.id,
            label: tx.label,
            sub: parts.joined(separator: " · "),
            proof: mark,
            amount: isAll && isMove ? balanceText(tx.amount) : signedText(tx.amount, tx.direction),
            isIncome: tx.direction == .in && !(isAll && isMove),
            isPlanned: isPlanned,
            isDue: isPlanned && at <= now,
            categoryId: tx.categoryId,
            thread: thread,
            transferId: tx.transferId
        )
        if at <= now {
            pastRows.append((at, tx, row))
        } else if at <= horizon {
            planned.append((at, row))
        } else {
            beyond += 1
        }
    }

    pastRows.sort { $0.at > $1.at }
    var days: [BoardDay] = []
    var dayRows: [(tx: TransactionDto, row: BoardRow)] = []
    var dayStart: Date?
    func closeDay() {
        guard let start = dayStart, !dayRows.isEmpty else { return }
        days.append(BoardDay(
            id: "day:\(Int(start.timeIntervalSince1970))",
            title: dayTitle(start, now: now, words: words),
            total: dayTotal(dayRows.map(\.tx)),
            rows: dayRows.map(\.row)
        ))
    }
    for entry in pastRows {
        let start = words.calendar.startOfDay(for: entry.at)
        if start != dayStart {
            closeDay()
            dayStart = start
            dayRows = []
        }
        dayRows.append((entry.tx, entry.row))
    }
    closeDay()

    return Board(header: header, days: days, planned: planned.sorted { $0.at < $1.at }.map(\.row), beyond: beyond)
}

private func boardHeader(shown: [BoardInput], isAll: Bool, now: Date, words: DateWords) -> BoardHeader {
    let currency = leadingCurrency(shown.map(\.account.currency)) ?? "GHS"
    let counted = shown.filter { $0.account.currency == currency }
    let total = counted.reduce(Int64(0)) { $0 + $1.balance.minorUnits }
    return BoardHeader(
        currency: currency,
        balance: balanceText(MoneyDto(minorUnits: total, currency: currency)),
        date: words.weekdayDayMonth(now),
        serial: isAll && counted.count > 1
            ? counted.map { SerialEntry(id: $0.account.id, name: $0.account.name, balance: balanceText($0.balance)) }
            : []
    )
}

/// `Today`, `Yesterday`, or `Tuesday 8 Nov`.
func dayTitle(_ day: Date, now: Date, words: DateWords) -> String {
    let calendar = words.calendar
    if calendar.isDate(day, inSameDayAs: now) { return "Today" }
    if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(day, inSameDayAs: yesterday) {
        return "Yesterday"
    }
    return words.dayHead(day)
}

/// What a day's spending and income came to.
func dayTotal(_ rows: [TransactionDto]) -> String {
    let counted = rows.filter { $0.transferId == nil }
    guard let currency = counted.first?.amount.currency else { return "not counted" }
    guard counted.allSatisfy({ $0.amount.currency == currency }) else { return "" }
    let sum = counted.reduce(Int64(0)) { $0 + ($1.direction == .in ? $1.amount.minorUnits : -$1.amount.minorUnits) }
    return signedTotal(sum, currency: currency)
}

// MARK: - Waiting

/// The plum head over the waiting lines: `2 alerts waiting for you`.
public func waitingTitle(_ count: Int) -> String {
    count == 1 ? "1 alert waiting for you" : "\(count) alerts waiting for you"
}

/// Where the waiting lines came from, beside the head.
public func waitingSource(_ lines: [InboxLineDto]) -> String {
    let sources = Set(lines.map(\.source))
    if sources.isSubset(of: [.csv, .ofx]) { return "from your statement import" }
    if sources == [.sms] { return "from your texts" }
    if sources == [.receipt] { return "from your receipts" }
    return "from your imports"
}

/// A waiting line's sub: `MTN MoMo · 09:38 · not counted yet`. A statement line carries a day
/// and no time, so it shows the day; an alert from today shows its time.
public func waitingSub(_ line: InboxLineDto, accountName: String?, now: Date, words: DateWords) -> String {
    let at = instant(line.candidate.bookedAt)
    let isStatement = line.source == .csv || line.source == .ofx
    let when = !isStatement && words.calendar.isDate(at, inSameDayAs: now) ? words.time(at) : words.short(at)
    return [accountName, when, "not counted yet"].compactMap { $0 }.joined(separator: " · ")
}

// MARK: - Budgets

/// The field over Budgets: what is left of every cap in one currency this period.
public struct BudgetsSummary: Equatable, Sendable {
    public let currency: String
    public let left: String
    public let cap: String
    /// `1,186 spent · 10 days to go · 1 over its cap`.
    public let meta: String
    /// The period and currency: `November · GH₵`.
    public let period: String
}

/// Adds up this period's budgets in the leading currency, or nil when none is running.
public func budgetsSummary(_ views: [BudgetViewDto], today: Date, words: DateWords) -> BudgetsSummary? {
    let running = views.compactMap(\.now)
    guard let currency = leadingCurrency(running.map(\.cap.currency)) else { return nil }
    let counted = running.filter { $0.cap.currency == currency }
    let cap = counted.reduce(Int64(0)) { $0 + $1.cap.minorUnits }
    let spent = counted.reduce(Int64(0)) { $0 + $1.spent.minorUnits }
    let over = counted.filter { $0.level == .over }.count
    let calendar = words.calendar
    let ends = counted.compactMap { calendarDay($0.periodEndsOn, calendar) }.min() ?? today
    let daysLeft = max((calendar.dateComponents([.day], from: calendar.startOfDay(for: today), to: ends).day ?? 0) + 1, 0)
    var meta = ["\(wholeText(MoneyDto(minorUnits: spent, currency: currency))) spent"]
    meta.append(daysLeft == 1 ? "last day" : "\(daysLeft) days to go")
    if over > 0 { meta.append(over == 1 ? "1 over its cap" : "\(over) over their caps") }
    let start = counted.compactMap { calendarDay($0.periodStartsOn, calendar) }.min() ?? today
    return BudgetsSummary(
        currency: currency,
        left: wholeText(MoneyDto(minorUnits: cap - spent, currency: currency)),
        cap: wholeText(MoneyDto(minorUnits: cap, currency: currency)),
        meta: meta.joined(separator: " · "),
        period: "\(words.month(start)) · \(currencyMark(currency))"
    )
}

/// One budget as the design lists it.
public struct BudgetCard: Identifiable, Equatable, Sendable {
    public let id: String
    public let name: String
    /// What is left, or how far over, in whole units without a sign.
    public let left: String
    public let isOver: Bool
    public let meter: Meter
    public let pace: Double
    /// `431 of 500`.
    public let footLeft: String
    /// `123%` when over; otherwise how spending sits against an even pace.
    public let footRight: String
    /// The same, spoken: `Transport, 246 spent of a 200 cap, 23 percent over`.
    public let spoken: String
}

/// The budgets in this period, worst first: the most used share of its cap leads.
public func budgetCards(_ views: [BudgetViewDto], today: Date, calendar: Calendar) -> [BudgetCard] {
    views.compactMap { view -> (UInt16, BudgetCard)? in
        guard let now = view.now else { return nil }
        let isOver = now.level == .over
        let pace = paceAt(startsOn: now.periodStartsOn, endsOn: now.periodEndsOn, today: today, calendar: calendar)
        var left = wholeText(now.remaining)
        if left.hasPrefix(minusSign) { left.removeFirst() }
        let spent = wholeText(now.spent)
        let cap = wholeText(now.cap)
        let standing = budgetStanding(now, pace: pace)
        let spoken = isOver
            ? "\(view.name), \(spent) spent of a \(cap) cap, \(left) over"
            : "\(view.name), \(spent) of \(cap), \(left) left, \(standing.lowercased())"
        return (now.usedBps, BudgetCard(
            id: view.budget.id,
            name: view.name,
            left: left,
            isOver: isOver,
            meter: meter(usedBps: Int(now.usedBps)),
            pace: pace,
            footLeft: "\(spent) of \(cap)",
            footRight: standing,
            spoken: spoken
        ))
    }
    .sorted { $0.0 > $1.0 }
    .map(\.1)
}

/// How a budget stands: the share used once over; `Tight` past its warning line; `Running
/// ahead` when spending is ahead of an even pace; `Under pace` otherwise.
func budgetStanding(_ now: BudgetStatusDto, pace: Double) -> String {
    switch now.level {
    case .over: return usedLabel(Int(now.usedBps))
    case .warning: return "Tight"
    case .under:
        let usedAlong = Double(now.usedBps) / 10_000 * capAt
        return usedAlong > pace ? "Running ahead" : "Under pace"
    }
}

// MARK: - Outlook

/// The balance walked forward across one account or several of one currency.
public struct OutlookWalk: Equatable, Sendable {
    public struct Step: Equatable, Sendable {
        public let at: Date
        public let balance: Int64
        public let label: String
    }

    public let currency: String
    public let from: Date
    public let until: Date
    public let start: Int64
    public let steps: [Step]

    /// The lowest balance and the step that reaches it; a nil step means now is the lowest.
    public var low: (balance: Int64, step: Step?) {
        var lowest: (Int64, Step?) = (start, nil)
        for step in steps where step.balance < lowest.0 { lowest = (step.balance, step) }
        return lowest
    }

    public var high: Int64 { steps.map(\.balance).max().map { max($0, start) } ?? start }
}

/// Walks the outlooks of one currency together: the leading currency's accounts, every
/// planned row in date order, each moving the total by its amount.
public func outlookWalk(_ outlooks: [OutlookDto]) -> OutlookWalk? {
    guard let currency = leadingCurrency(outlooks.map(\.account.currency)) else { return nil }
    let counted = outlooks.filter { $0.account.currency == currency }
    guard let first = counted.first else { return nil }
    var balance = counted.reduce(Int64(0)) { $0 + $1.start.minorUnits }
    let start = balance
    let points = counted.flatMap(\.points).sorted { instant($0.transaction.bookedAt) < instant($1.transaction.bookedAt) }
    var steps: [OutlookWalk.Step] = []
    for point in points {
        let tx = point.transaction
        balance += tx.direction == .in ? tx.amount.minorUnits : -tx.amount.minorUnits
        steps.append(OutlookWalk.Step(at: instant(tx.bookedAt), balance: balance, label: tx.label))
    }
    return OutlookWalk(currency: currency, from: instant(first.from), until: instant(first.until), start: start, steps: steps)
}

/// The sentence under the low point, with the day set in bold.
public struct LowSentence: Equatable, Sendable {
    public let lead: String
    public let bold: String
    public let tail: String
}

/// `You go below zero. Lowest on` **15 Feb**`, after Rent to Mr Owusu.`
public func lowSentence(_ walk: OutlookWalk, words: DateWords) -> LowSentence {
    let low = walk.low
    guard let step = low.step else {
        return low.balance < 0
            ? LowSentence(lead: "You're below zero now, and nothing planned brings it lower.", bold: "", tail: "")
            : LowSentence(lead: "You stay above zero. Today is the lowest point.", bold: "", tail: "")
    }
    let lead = low.balance < 0 ? "You go below zero. Lowest on " : "You stay above zero. Lowest on "
    return LowSentence(lead: lead, bold: words.short(step.at), tail: ", after \(step.label).")
}

/// The walk's vertical scale: one scale above and below zero, with at least a sixth of the
/// height kept below zero so the zero rule never sits on the floor.
public struct WalkScale: Equatable, Sendable {
    public let top: Int64
    public let bottom: Int64

    public init(_ walk: OutlookWalk) {
        let top = max(walk.high, 1)
        let floor = -Int64((Double(top) * 0.16).rounded())
        self.top = top
        self.bottom = min(walk.low.balance, floor)
    }

    /// How far down the chart `balance` sits, from 0 at the top to 1 at the bottom.
    public func depth(_ balance: Int64) -> Double {
        let span = Double(top - bottom)
        guard span > 0 else { return 0.5 }
        return Double(top - balance) / span
    }
}

/// The ranges Outlook offers, in days.
public let outlookRanges = [30, 60, 90]

/// The range control's label: `To 10 Dec`.
public func outlookRangeLabel(days: Int, from: Date, words: DateWords) -> String {
    let end = words.calendar.date(byAdding: .day, value: days, to: from) ?? from
    return "To \(words.short(end))"
}
