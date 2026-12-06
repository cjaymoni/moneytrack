import Foundation

// What the budget, repeating, category and import forms say and check, as plain functions,
// so the words and the checks can be tested without a screen. The wording follows Android's,
// so the two apps refuse the same things in the same words.

// MARK: Amounts and refusals

/// An amount as typed: read to minor units, or refused with what to fix.
public enum TypedAmount: Equatable, Sendable {
    case read(Int64)
    case refused(String)
}

/// Reads `typed` as an amount above zero in `currency`, in Rust: strict, never rounded.
public func positiveAmount(_ typed: String, currency: String) -> TypedAmount {
    guard case .read(let minorUnits) = anyAmount(typed, currency: currency) else { return anyAmount(typed, currency: currency) }
    return minorUnits > 0 ? .read(minorUnits) : .refused("Enter an amount above zero.")
}

/// Reads `typed` as an amount of either sign in `currency`, in Rust: a count of an overdrawn
/// account is below zero.
public func anyAmount(_ typed: String, currency: String) -> TypedAmount {
    do {
        return .read(try Ledger.parse(amount: typed.trimmingCharacters(in: .whitespaces), currency: currency).minorUnits)
    } catch let refusal as BridgeError {
        return .refused(amountProblem(refusal, currency: currency))
    } catch {
        return .refused("That amount could not be read.")
    }
}

// MARK: Correcting a balance

/// What a count of an account came to.
public enum CountResult: Equatable, Sendable {
    /// The count agreed with the ledger: nothing was written.
    case agreed(counted: MoneyDto)
    /// One adjustment was written; `adjustmentId` is what Undo deletes.
    case adjusted(ledger: MoneyDto, counted: MoneyDto, signed: String, adjustmentId: String)
    /// The adjustment was taken back.
    case undone

    public init(_ found: ReconciledDto) {
        guard let adjustment = found.adjustment else {
            self = .agreed(counted: found.counted)
            return
        }
        self = .adjusted(ledger: found.ledger, counted: found.counted,
                         signed: signedText(adjustment.amount, adjustment.direction), adjustmentId: adjustment.id)
    }

    /// The sentence a count ends with.
    public var sentence: String {
        switch self {
        case .agreed(let counted):
            return "Already right: the balance here is also \(balanceText(counted)) \(counted.currency)."
        case .adjusted(let ledger, let counted, let signed, _):
            return "The balance here was \(balanceText(ledger)); you entered \(balanceText(counted)). Added an adjustment of \(signed)."
        case .undone:
            return "Undone. The balance is back to what it was."
        }
    }
}

/// What to say about an amount Rust would not read. Matched on Rust's own words, as Android
/// does: a reworded reason fails a test rather than quietly showing the fallback.
func amountProblem(_ refusal: BridgeError, currency: String) -> String {
    switch refusal {
    case .InvalidAmount(_, let reason):
        if reason.contains("decimal places") { return "That has more decimal places than \(currency) uses." }
        if reason.contains("larger than") || reason.contains("out of range") { return "That is larger than any one entry can be." }
        return "Enter the amount as digits, like 12.50 — no commas."
    case .InvalidCurrency:
        return "\(currency) is not a currency this app knows."
    default:
        return "That amount could not be read."
    }
}

/// The store's own reason when it refused what was asked, which says what to change;
/// otherwise `fallback`, which says to try again.
public func refusalOr(_ error: Error, _ fallback: String) -> String {
    guard case .Invalid(_, let reason) = error as? StoreError, let first = reason.first else { return fallback }
    return first.uppercased() + reason.dropFirst() + "."
}

// MARK: Budgets

/// The warnings a person can pick, in basis points of the limit; 0 never warns.
public let warnChoices = [0, 5_000, 7_000, 8_000, 9_000]
public let defaultWarnBps = 8_000

/// How a warning reads in a picker: `At 80%`, or `Never`.
public func warnLabel(_ bps: Int) -> String { bps == 0 ? "Never" : "At \(bps / 100)%" }

/// How often a budget renews, after its limit: `a month`.
public func periodWord(_ period: BudgetPeriod) -> String {
    switch period {
    case .weekly: return "a week"
    case .monthly: return "a month"
    case .yearly: return "a year"
    }
}

/// One period, as a noun: `month`.
public func periodNoun(_ period: BudgetPeriod) -> String {
    switch period {
    case .weekly: return "week"
    case .monthly: return "month"
    case .yearly: return "year"
    }
}

/// A period's name in a picker.
public func periodName(_ period: BudgetPeriod) -> String {
    switch period {
    case .weekly: return "Weekly"
    case .monthly: return "Monthly"
    case .yearly: return "Yearly"
    }
}

// MARK: Repeating payments

/// The "repeats every" counts a person can pick.
public let intervalChoices = [1, 2, 3, 4, 6]

/// The earliest first date a series may have: a year back, as the store allows.
public func earliestSeriesStart(today: Date, calendar: Calendar) -> Date {
    let yearBack = calendar.date(byAdding: .year, value: -1, to: today) ?? today
    return calendar.date(byAdding: .day, value: 1, to: yearBack) ?? today
}

/// How a series repeats, in words: `Every month on the 1st`, `Every 2 weeks on Friday`.
public func cadence(_ freq: RecurrenceFreq, interval: Int, startsOn: Date, words: DateWords) -> String {
    func every(_ one: String, _ many: String) -> String { interval == 1 ? "Every \(one)" : "Every \(interval) \(many)" }
    let calendar = words.calendar
    switch freq {
    case .daily:
        return every("day", "days")
    case .weekly:
        return "\(every("week", "weeks")) on \(words.weekday(startsOn))"
    case .monthly:
        let day = calendar.component(.day, from: startsOn)
        let shorter = day > 28 ? ", or the last day of a shorter month" : ""
        return "\(every("month", "months")) on the \(ordinalDay(startsOn, words))\(shorter)"
    case .yearly:
        return "\(every("year", "years")) on \(words.dayMonth(startsOn))"
    }
}

/// The add form's summary as it is filled in: `Every month on the 1st, from Tuesday 1
/// December 2026.` A first date already gone says what happens to the dates before today.
public func seriesSummary(
    _ freq: RecurrenceFreq,
    interval: Int,
    startsOn: Date,
    endsOn: Date?,
    today: Date,
    words: DateWords
) -> String {
    let calendar = words.calendar
    let until = endsOn.map { " until \(words.long($0))" } ?? ""
    let isPast = calendar.startOfDay(for: startsOn) < calendar.startOfDay(for: today)
    let past = isPast ? " Dates already past are added as planned, for you to mark as paid." : ""
    return "\(cadence(freq, interval: interval, startsOn: startsOn, words: words)), from \(words.long(startsOn))\(until).\(past)"
}

/// A frequency's name in a picker, singular or plural to suit `interval`.
public func freqName(_ freq: RecurrenceFreq, interval: Int) -> String {
    let isOne = interval == 1
    switch freq {
    case .daily: return isOne ? "day" : "days"
    case .weekly: return isOne ? "week" : "weeks"
    case .monthly: return isOne ? "month" : "months"
    case .yearly: return isOne ? "year" : "years"
    }
}

// MARK: Statement import

/// The largest statement Rust will read; a bigger file is refused before it is read.
public let mostStatementBytes = 5 * 1024 * 1024

/// How many lines the "how it reads" check shows.
public let sampleLineCount = 3

/// Which kind of statement a file is: OFX by its extension (.ofx, .qfx) or by the header at
/// its start, which banks write even when the name says nothing; otherwise CSV.
public func statementFormat(name: String?, bytes: Data) -> StatementFormat {
    let lower = (name ?? "").lowercased()
    if lower.hasSuffix(".ofx") || lower.hasSuffix(".qfx") { return .ofx }
    let start = String(decoding: bytes.prefix(1024), as: UTF8.self).uppercased()
    return start.contains("OFXHEADER") || start.contains("<OFX>") ? .ofx : .csv
}

/// Which column holds what, as the person is choosing it. Columns count from 0; nil is "not
/// chosen". The money is in one signed column, or in two when `isSplit`.
public struct MappingForm: Equatable, Sendable {
    public var skipRows = 0
    public var hasHeader = true
    public var date: Int?
    public var dateFormat: CsvDateFormat = .dayMonthYear
    public var isSplit = false
    public var amount: Int?
    public var moneyIn: Int?
    public var moneyOut: Int?
    public var label: Int?
    public var counterparty: Int?
    public var reference: Int?
    public var balance: Int?

    public init(
        skipRows: Int = 0, hasHeader: Bool = true, date: Int? = nil, dateFormat: CsvDateFormat = .dayMonthYear,
        isSplit: Bool = false, amount: Int? = nil, moneyIn: Int? = nil, moneyOut: Int? = nil, label: Int? = nil,
        counterparty: Int? = nil, reference: Int? = nil, balance: Int? = nil
    ) {
        self.skipRows = skipRows
        self.hasHeader = hasHeader
        self.date = date
        self.dateFormat = dateFormat
        self.isSplit = isSplit
        self.amount = amount
        self.moneyIn = moneyIn
        self.moneyOut = moneyOut
        self.label = label
        self.counterparty = counterparty
        self.reference = reference
        self.balance = balance
    }
}

/// A form checked: the mapping to import with, or what is still missing.
public enum CheckedForm: Equatable, Sendable {
    case ready(CsvMappingDto)
    case incomplete(String)
}

/// Checks a form and, if it is complete, turns it into the mapping Rust reads.
///
/// The date, the amount and the description must each be their own column: a statement that
/// really shared one would not read anyway, and the likelier story is a slip of the finger.
/// The optional columns may not reuse the date or an amount column, for the same reason.
public func checkForm(_ form: MappingForm, delimiter: CsvDelimiter) -> CheckedForm {
    guard let date = form.date else { return .incomplete("Choose the column with the date.") }
    guard let label = form.label else { return .incomplete("Choose the column with the description.") }
    let amount: CsvAmountColumns
    let amountColumns: [Int]
    if form.isSplit {
        guard let moneyIn = form.moneyIn else { return .incomplete("Choose the column for money in.") }
        guard let moneyOut = form.moneyOut else { return .incomplete("Choose the column for money out.") }
        amount = .split(moneyIn: UInt16(clamping: moneyIn), moneyOut: UInt16(clamping: moneyOut))
        amountColumns = [moneyIn, moneyOut]
    } else {
        guard let column = form.amount else { return .incomplete("Choose the column with the amount.") }
        amount = .signed(column: UInt16(clamping: column))
        amountColumns = [column]
    }
    let required = [date, label] + amountColumns
    if Set(required).count != required.count {
        return .incomplete("The date, the description and the amount each need their own column.")
    }
    let optional = [form.counterparty, form.reference, form.balance].compactMap { $0 }
    if optional.contains(where: { $0 == date || amountColumns.contains($0) }) {
        return .incomplete("The payee, reference and balance can't share the date or amount column.")
    }
    return .ready(CsvMappingDto(
        delimiter: delimiter,
        skipRows: UInt16(clamping: form.skipRows),
        hasHeader: form.hasHeader,
        date: UInt16(clamping: date),
        dateFormat: form.dateFormat,
        amount: amount,
        label: UInt16(clamping: label),
        counterparty: form.counterparty.map { UInt16(clamping: $0) },
        reference: form.reference.map { UInt16(clamping: $0) },
        balance: form.balance.map { UInt16(clamping: $0) }
    ))
}

/// A saved mapping as a form to start from.
public func formOf(_ mapping: CsvMappingDto) -> MappingForm {
    var form = MappingForm(
        skipRows: Int(mapping.skipRows),
        hasHeader: mapping.hasHeader,
        date: Int(mapping.date),
        dateFormat: mapping.dateFormat,
        label: Int(mapping.label),
        counterparty: mapping.counterparty.map(Int.init),
        reference: mapping.reference.map(Int.init),
        balance: mapping.balance.map(Int.init)
    )
    switch mapping.amount {
    case .signed(let column):
        form.amount = Int(column)
    case .split(let moneyIn, let moneyOut):
        form.isSplit = true
        form.moneyIn = Int(moneyIn)
        form.moneyOut = Int(moneyOut)
    }
    return form
}

/// Header words that name each column, as banks in Ghana and elsewhere print them.
private let dateWords = ["date"]
private let labelWords = ["description", "narration", "details", "particulars", "memo", "remarks", "narrative"]
private let amountWords = ["amount"]
private let moneyOutWords = ["debit", "withdrawal", "paid out", "money out"]
private let moneyInWords = ["credit", "deposit", "paid in", "money in"]
private let balanceWords = ["balance"]
private let referenceWords = ["reference", "ref"]
private let counterpartyWords = ["payee", "beneficiary", "counterparty"]

/// A first guess at the form from a preview: columns found by their header words, and the
/// order of the date read off the first rows. Only a guess: the person sees how the first
/// lines read before importing, and a file without recognisable headers leaves every column
/// to be chosen.
public func guessForm(_ rows: [[String]]) -> MappingForm {
    // The header is the first row naming both a date and a money column, in different
    // cells: banks often print "Statement date: 01/11/2026" above it.
    func names(_ cells: [[String]], _ terms: [String], except: Set<Int> = []) -> Int? {
        cells.indices.first { index in
            !except.contains(index) && terms.contains { term in term.split(separator: " ").allSatisfy { cells[index].contains(String($0)) } }
        }
    }
    let headerAt = rows.firstIndex { row in
        let cells = row.map(headerWords)
        guard let date = names(cells, dateWords) else { return false }
        return names(cells, amountWords + moneyInWords + moneyOutWords, except: [date]) != nil
    }
    guard let headerAt else { return MappingForm(hasHeader: false) }
    let header = rows[headerAt].map(headerWords)
    func find(_ terms: [String], _ except: Set<Int>) -> Int? { names(header, terms, except: except) }

    let date = find(dateWords, [])
    let taken = Set([date].compactMap { $0 })
    // Two money columns before one: "Debit Amount" and "Credit Amount" both say amount.
    let moneyOut = find(moneyOutWords, taken)
    let moneyIn = find(moneyInWords, taken.union([moneyOut].compactMap { $0 }))
    let isSplit = moneyIn != nil && moneyOut != nil
    let amount = isSplit ? nil : find(amountWords, taken)
    let amountColumns = Set((isSplit ? [moneyIn, moneyOut] : [amount]).compactMap { $0 })
    let label = find(labelWords, taken.union(amountColumns))
    let used = taken.union(amountColumns).union([label].compactMap { $0 })
    let balance = find(balanceWords, used)
    let reference = find(referenceWords, used.union([balance].compactMap { $0 }))
    let counterparty = find(counterpartyWords, used.union([balance, reference].compactMap { $0 }))
    let dates = date.map { column in rows.dropFirst(headerAt + 1).compactMap { $0.indices.contains(column) ? $0[column] : nil } } ?? []
    return MappingForm(
        skipRows: headerAt,
        hasHeader: true,
        date: date,
        dateFormat: guessDateFormat(dates),
        isSplit: isSplit,
        amount: amount,
        moneyIn: isSplit ? moneyIn : nil,
        moneyOut: isSplit ? moneyOut : nil,
        label: label,
        counterparty: counterparty,
        reference: reference,
        balance: balance
    )
}

/// A header cell as lower-case words: `Value Date (GMT)` is value, date, gmt.
private func headerWords(_ cell: String) -> [String] {
    cell.lowercased().split { !$0.isLetter && !$0.isNumber }.map(String.init)
}

/// The order of day, month and year in `samples`: year first when every sample starts with
/// four digits, month first when a month name or a number over 12 says so, and day first
/// otherwise, which is how dates are written in Ghana.
public func guessDateFormat(_ samples: [String]) -> CsvDateFormat {
    let separators = CharacterSet(charactersIn: "/-. ,")
    let parts = samples
        .map { $0.trimmingCharacters(in: .whitespaces).components(separatedBy: separators).filter { !$0.isEmpty } }
        .filter { $0.count >= 3 }
    if parts.isEmpty { return .dayMonthYear }
    if parts.allSatisfy({ $0[0].count == 4 && $0[0].allSatisfy(\.isNumber) }) { return .yearMonthDay }
    let monthsInYear = 12
    let isMonthFirst = parts.contains { ($0[0].first?.isLetter ?? false) || (Int($0[1]) ?? 0) > monthsInYear }
    let isDayFirst = parts.contains { ($0[1].first?.isLetter ?? false) || (Int($0[0]) ?? 0) > monthsInYear }
    return isMonthFirst && !isDayFirst ? .monthDayYear : .dayMonthYear
}

/// Where a CSV import starts: the rows it shows, the delimiter they were split on, and the
/// column form.
public struct CsvStart: Equatable, Sendable {
    public let delimiter: CsvDelimiter
    public let rows: [[String]]
    public let form: MappingForm
}

/// Starts from the account's saved mapping when its dates read in this file, split on its
/// own delimiter; otherwise from the file as sniffed, with the columns guessed afresh. A
/// mapping whose dates don't read was made for some other layout and would have every line
/// refused, and its delimiter is as suspect as its columns.
///
/// - Parameters:
///   - sniffed: the file split on the delimiter the core guessed, carrying the saved mapping.
///   - asSaved: the file split on the saved mapping's delimiter, when that differs from the
///     guessed one; `nil` when it is the same, or there is no saved mapping.
public func csvStart(sniffed: CsvPreviewDto, asSaved: CsvPreviewDto?) -> CsvStart {
    if let saved = sniffed.savedMapping {
        let rows = asSaved?.rows ?? sniffed.rows
        if csvDatesFit(rows: rows, mapping: saved) {
            return CsvStart(delimiter: asSaved?.delimiter ?? sniffed.delimiter, rows: rows, form: formOf(saved))
        }
    }
    return CsvStart(delimiter: sniffed.delimiter, rows: sniffed.rows, form: guessForm(sniffed.rows))
}

/// What each column is called: its header when the file has one, otherwise `Column N`.
public func columnNames(_ rows: [[String]], form: MappingForm) -> [String] {
    let width = rows.map(\.count).max() ?? 0
    let header = form.hasHeader && rows.indices.contains(form.skipRows) ? rows[form.skipRows] : []
    return (0..<width).map { index in
        let name = header.indices.contains(index) ? header[index].trimmingCharacters(in: .whitespaces) : ""
        return name.isEmpty ? "Column \(index + 1)" : name
    }
}

/// One line as the current form reads it, for checking before importing.
public struct SampleLine: Equatable, Sendable {
    public let date: String
    public let label: String
    public let amount: String
}

/// The first lines as the form would read them, cell for cell. Not a parse (Rust does that),
/// but enough to see the date is in the date column and the money in the money column.
public func sampleLines(_ rows: [[String]], form: MappingForm, count: Int = sampleLineCount) -> [SampleLine] {
    let first = form.skipRows + (form.hasHeader ? 1 : 0)
    func cell(_ row: [String], _ column: Int?) -> String {
        guard let column, row.indices.contains(column) else { return "" }
        return row[column].trimmingCharacters(in: .whitespaces)
    }
    return rows.dropFirst(first)
        .filter { row in row.contains { !$0.trimmingCharacters(in: .whitespaces).isEmpty } }
        .prefix(count)
        .map { row in
            let amount: String
            if form.isSplit {
                let moneyIn = cell(row, form.moneyIn)
                let moneyOut = cell(row, form.moneyOut)
                if !moneyOut.isEmpty && moneyIn.isEmpty {
                    amount = "out \(moneyOut)"
                } else if !moneyIn.isEmpty && moneyOut.isEmpty {
                    amount = "in \(moneyIn)"
                } else {
                    amount = [moneyIn, moneyOut].filter { !$0.isEmpty }.joined(separator: " / ")
                }
            } else {
                amount = cell(row, form.amount)
            }
            return SampleLine(date: cell(row, form.date), label: cell(row, form.label), amount: amount)
        }
}

/// What an import did, in a sentence.
public func importSummary(_ imported: ImportedDto) -> String {
    let read = Int(imported.read)
    let added = Int(imported.added)
    let seen = Int(imported.alreadySeen)
    if read == 0 { return "No lines could be read from this file." }
    let lines = read == 1 ? "1 line" : "\(read) lines"
    var parts = [added == 1 ? "1 is new" : "\(added) are new"]
    if seen > 0 { parts.append("\(seen) \(seen == 1 ? "was" : "were") already imported") }
    return "Read \(lines): \(parts.joined(separator: ", "))."
}

/// The lines left out, one per entry, and how many more there were than are listed.
public func problemLines(_ imported: ImportedDto) -> [String] {
    let listed = imported.problems.map { problem -> String in
        let reason = problem.reason
        let capitalised = (reason.first.map { String($0).uppercased() } ?? "") + reason.dropFirst()
        return "Line \(problem.lineNo): \(capitalised)"
    }
    let more = Int(imported.problemCount) - listed.count
    return more > 0 ? listed + ["and \(more) more"] : listed
}

/// A delimiter's name in a picker.
public func delimiterName(_ delimiter: CsvDelimiter) -> String {
    switch delimiter {
    case .comma: return "Comma"
    case .semicolon: return "Semicolon"
    case .tab: return "Tab"
    case .pipe: return "Pipe"
    }
}

/// A date order's name in a picker, with an example.
public func dateFormatName(_ format: CsvDateFormat) -> String {
    switch format {
    case .dayMonthYear: return "Day first, 03/11/2026"
    case .monthDayYear: return "Month first, 11/03/2026"
    case .yearMonthDay: return "Year first, 2026-11-03"
    }
}
