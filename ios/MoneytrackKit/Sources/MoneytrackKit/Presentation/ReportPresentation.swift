import Foundation

// Choosing a report, and where every word of its PDF goes, worked out without drawing.
//
// The layout is plain data (text at a point, a rule across) so it is tested without UIKit:
// what is on which page, that nothing runs off the bottom, that a long payee is cut rather
// than drawn over the amount. Drawing it is the app's, and is only that. Every figure is
// Rust's: this file places them and adds the thousands commas. It follows Android's
// ReportLayout.kt, word for word and point for point.

/// The earliest year a report can be asked for: mobile money reached Ghana in 2009, so no
/// real ledger reaches back further, and a floor stops "Earlier" walking to year one.
public let earliestReportYear = 2000

/// How much a report covers.
public enum ReportSpan: String, CaseIterable, Sendable {
    case month = "Month"
    case year = "Year"
}

/// What a report is saved as.
public enum ReportFormat: String, CaseIterable, Sendable {
    case pdf = "PDF"
    case csv = "CSV"

    public var fileExtension: String { self == .pdf ? "pdf" : "csv" }

    /// What each format is for, said under the choice.
    public var help: String {
        switch self {
        case .pdf: return "To read, print or send. Totals by category, then every transaction."
        case .csv: return "To open in a spreadsheet. One line per transaction."
        }
    }
}

/// The days a report covers, both ends inclusive, and what it is called.
public struct ReportPeriod: Equatable, Sendable {
    public let firstDay: Date
    public let lastDay: Date
    public let title: String
    public let fileStem: String
}

/// The report a person is choosing: a month or a year, as a PDF or a CSV. `month` is held in
/// both spans, so switching to Year and back returns to the same month.
public struct ReportChoice: Equatable, Sendable {
    public var span: ReportSpan
    /// Any day in the month chosen; in Year it says only which year.
    public var month: Date
    public var format: ReportFormat

    /// A month's PDF report on this month.
    public init(today: Date, span: ReportSpan = .month, format: ReportFormat = .pdf) {
        self.span = span
        self.month = today
        self.format = format
    }

    public func period(_ words: DateWords) -> ReportPeriod {
        let calendar = words.calendar
        let parts = calendar.dateComponents([.year, .month], from: month)
        let year = parts.year ?? earliestReportYear
        switch span {
        case .month:
            let first = calendar.date(from: parts) ?? month
            let last = calendar.date(byAdding: DateComponents(month: 1, day: -1), to: first) ?? first
            return ReportPeriod(firstDay: first, lastDay: last, title: words.monthYear(first),
                                fileStem: String(format: "moneytrack-report-%04d-%02d", year, parts.month ?? 1))
        case .year:
            let first = calendar.date(from: DateComponents(year: year, month: 1, day: 1)) ?? month
            let last = calendar.date(from: DateComponents(year: year, month: 12, day: 31)) ?? month
            return ReportPeriod(firstDay: first, lastDay: last, title: String(year), fileStem: "moneytrack-report-\(year)")
        }
    }

    /// The name the file is saved under.
    public func fileName(_ words: DateWords) -> String { "\(period(words).fileStem).\(format.fileExtension)" }

    public func canGoEarlier(_ calendar: Calendar) -> Bool {
        let parts = calendar.dateComponents([.year, .month], from: month)
        let year = parts.year ?? earliestReportYear
        return span == .month ? (year > earliestReportYear || (parts.month ?? 1) > 1) : year > earliestReportYear
    }

    /// Never past the month, or year, `today` is in.
    public func canGoLater(today: Date, calendar: Calendar) -> Bool {
        let granularity: Calendar.Component = span == .month ? .month : .year
        return calendar.compare(month, to: today, toGranularity: granularity) == .orderedAscending
    }

    /// One month or year back, or this choice if there is none earlier.
    public func earlier(_ calendar: Calendar) -> ReportChoice {
        guard canGoEarlier(calendar) else { return self }
        var next = self
        next.month = calendar.date(byAdding: span == .month ? .month : .year, value: -1, to: month) ?? month
        return next
    }

    /// One month or year on, or this choice if that would pass `today`. A year step that lands
    /// on this year keeps its month no later than this one.
    public func later(today: Date, calendar: Calendar) -> ReportChoice {
        guard canGoLater(today: today, calendar: calendar) else { return self }
        var next = self
        let moved = calendar.date(byAdding: span == .month ? .month : .year, value: 1, to: month) ?? month
        next.month = min(moved, today)
        return next
    }
}

// MARK: Laying out the PDF

/// An A4 page in PDF points, 1/72 inch, and the space left clear at every edge.
public let reportPageWidth: Double = 595
public let reportPageHeight: Double = 842
public let reportPageMargin: Double = 48

/// Said when a period has no rows at all.
public let nothingRecorded = "Nothing was recorded in this period."
/// Said under a table that lists a move between the person's own accounts.
public let transfersNote = "Moves between your own accounts are listed but not counted in the totals."
/// Said for a section whose rows are all such moves.
public let onlyTransfers = "Only moves between your own accounts: nothing counted as spending or income."
/// The transactions table's column headings.
public let reportHeadings = ["Date", "Description", "Category", "Account", "Amount"]

/// The few kinds of text on a report, each one size and weight.
public enum ReportTextStyle: CaseIterable, Sendable {
    case title, heading, label, body, small

    public var size: Double {
        switch self {
        case .title: return 18
        case .heading: return 12
        case .label, .body: return 9
        case .small: return 7.5
        }
    }

    public var isBold: Bool { self == .title || self == .heading || self == .label }

    var lineHeight: Double { size * 1.5 }
}

/// One thing drawn on a page. Coordinates are points from the page's top left.
public enum ReportItem: Equatable, Sendable {
    /// `x` is where the text starts, or where it ends if `isEndAligned`; `baseline` is its foot.
    case text(String, x: Double, baseline: Double, style: ReportTextStyle, isEndAligned: Bool, isMuted: Bool)
    /// A horizontal line; a strong one heads a list.
    case rule(fromX: Double, toX: Double, y: Double, isStrong: Bool)
}

/// Lays out `report` on `period` as A4 pages: a title, then for each currency its totals, its
/// categories and every row, then a footer on each page with its number.
///
/// - Parameters:
///   - madeOn: the day written under the title.
///   - width: measures text as the drawing will draw it.
public func layOutReport(_ report: ReportDto, period: ReportPeriod, madeOn: Date, words: DateWords,
                         width: @escaping (String, ReportTextStyle) -> Double) -> [[ReportItem]] {
    var flow = PageFlow(width: width, words: words)
    flow.title(period, madeOn: madeOn)
    if report.sections.isEmpty { flow.paragraph(nothingRecorded) }
    for section in report.sections { flow.section(section, isOnlyOne: report.sections.count == 1) }
    return flow.finish(period)
}

/// Cuts `text` to fit `space`, ending it with an ellipsis. Cuts fall only between whole
/// characters as a reader sees them, which a Swift `Character` already is, so an accent, a
/// flag or a joined emoji is never split.
func fitted(_ text: String, style: ReportTextStyle, space: Double, width: (String, ReportTextStyle) -> Double) -> String {
    let flat = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    if width(flat, style) <= space { return flat }
    let characters = Array(flat)
    var low = 0
    var high = characters.count
    while low < high {
        let middle = (low + high + 1) / 2
        if width(String(characters[..<middle]) + ellipsis, style) <= space { low = middle } else { high = middle - 1 }
    }
    return low == 0 ? ellipsis : String(characters[..<low]).trimmingCharacters(in: .whitespaces) + ellipsis
}

private let ellipsis = "…"
private let footerHeight: Double = 24
private let gapHeight: Double = 8
private let indent: Double = 14
private let columnGap: Double = 8
/// Capital letters stand about this much of a font's size tall.
private let capHeight = 0.7
/// Where a note's baseline sits in its own line, from the top.
private let noteBaseline = 0.75

/// The transactions table's columns, left to right; Description takes what the rest leave.
private enum TableColumn: CaseIterable {
    case date, description, category, account, amount

    var fixedWidth: Double? {
        switch self {
        case .date: return 46
        case .description: return nil
        case .category: return 96
        case .account, .amount: return 78
        }
    }

    var isEndAligned: Bool { self == .amount }

    func width(_ left: Double, _ right: Double) -> Double {
        if let fixedWidth { return fixedWidth }
        let fixed = Self.allCases.compactMap(\.fixedWidth).reduce(0, +)
        return right - left - fixed - columnGap * Double(Self.allCases.count - 1)
    }

    /// Where text in this column is placed: its start, or its end if end-aligned.
    func x(_ left: Double, _ right: Double) -> Double {
        var start = left
        for column in Self.allCases {
            if column == self { return isEndAligned ? start + width(left, right) : start }
            start += column.width(left, right) + columnGap
        }
        return start
    }
}

/// Places lines down the page and starts a new one when the next would reach the footer. A
/// table's heading row is drawn again at the top of each page it continues onto.
private struct PageFlow {
    let width: (String, ReportTextStyle) -> Double
    let words: DateWords
    private let left = reportPageMargin
    private let right = reportPageWidth - reportPageMargin
    private let bottom = reportPageHeight - reportPageMargin - footerHeight
    private var pages: [[ReportItem]] = [[]]
    private var top = reportPageMargin
    private var isInTable = false

    init(width: @escaping (String, ReportTextStyle) -> Double, words: DateWords) {
        self.width = width
        self.words = words
    }

    private func longDay(_ date: Date) -> String { words.dayMonth(date) + " " + String(words.calendar.component(.year, from: date)) }

    private mutating func room(_ height: Double) {
        if top + height <= bottom { return }
        pages.append([])
        top = reportPageMargin
        if isInTable { tableHeading() }
    }

    private func baseline(_ style: ReportTextStyle, _ height: Double) -> Double { top + (height + style.size * capHeight) / 2 }

    private mutating func text(_ value: String, _ x: Double, _ style: ReportTextStyle, _ height: Double,
                               isEndAligned: Bool = false, isMuted: Bool = false) {
        pages[pages.count - 1].append(.text(value, x: x, baseline: baseline(style, height), style: style,
                                            isEndAligned: isEndAligned, isMuted: isMuted))
    }

    private mutating func rule(isStrong: Bool) {
        pages[pages.count - 1].append(.rule(fromX: left, toX: right, y: top, isStrong: isStrong))
    }

    /// One line of `style`: room for it, what `draw` puts on it, then the cursor below it.
    private mutating func line(_ style: ReportTextStyle, _ draw: (inout PageFlow, Double) -> Void) {
        let height = style.lineHeight
        room(height)
        draw(&self, height)
        top += height
    }

    mutating func title(_ period: ReportPeriod, madeOn: Date) {
        line(.title) { $0.text("Moneytrack report", $0.left, .title, $1) }
        line(.heading) { $0.text(period.title, $0.left, .heading, $1) }
        let span = "\(longDay(period.firstDay)) to \(longDay(period.lastDay)) · Made on \(longDay(madeOn))"
        line(.small) { $0.text(span, $0.left, .small, $1, isMuted: true) }
        top += gapHeight * 2
    }

    mutating func paragraph(_ value: String) {
        let shown = fitted(value, style: .body, space: right - left, width: width)
        line(.body) { $0.text(shown, $0.left, .body, $1) }
    }

    mutating func section(_ section: ReportSectionDto, isOnlyOne: Bool) {
        let breakdown = section.breakdown
        // The heading and its three figures stay together.
        room(ReportTextStyle.heading.lineHeight + ReportTextStyle.body.lineHeight * 2 + ReportTextStyle.label.lineHeight)
        line(.heading) { $0.text(isOnlyOne ? "Summary" : "In \(breakdown.currency)", $0.left, .heading, $1) }
        rule(isStrong: true)
        figure("Money in", balanceText(breakdown.income.total))
        figure("Money out", balanceText(breakdown.spending.total))
        figure("Net", balanceText(breakdown.net), isBold: true)
        top += gapHeight * 2
        let sides = [("Spending by category", breakdown.spending), ("Income by category", breakdown.income)].filter { !$0.1.lines.isEmpty }
        if sides.isEmpty {
            paragraph(onlyTransfers)
            top += gapHeight * 2
        }
        for (title, side) in sides { self.side(title, side) }
        transactions(section.rows)
    }

    private mutating func figure(_ label: String, _ amount: String, isBold: Bool = false) {
        let style: ReportTextStyle = isBold ? .label : .body
        line(style) {
            $0.text(label, $0.left, style, $1)
            $0.text(amount, $0.right, style, $1, isEndAligned: true)
        }
        rule(isStrong: false)
    }

    private mutating func side(_ title: String, _ side: SideDto) {
        room(ReportTextStyle.label.lineHeight + ReportTextStyle.body.lineHeight)
        line(.label) {
            $0.text(title, $0.left, .label, $1)
            $0.text(balanceText(side.total), $0.right, .label, $1, isEndAligned: true)
        }
        rule(isStrong: true)
        for line in side.lines { category(line) }
        top += gapHeight * 2
    }

    /// A category's line, then its children's, indented; a parent's own filings beside them.
    private mutating func category(_ line: LineDto) {
        share(line.name ?? "No category", line.share.label, balanceText(line.total), indent: 0, isMuted: line.categoryId == nil)
        for child in line.children { share(child.name, child.share.label, balanceText(child.total), indent: indent) }
        if !line.children.isEmpty && line.own.minorUnits != 0 {
            share("\(line.name ?? "No category"), other", line.ownShare.label, balanceText(line.own), indent: indent)
        }
        rule(isStrong: false)
    }

    private mutating func share(_ name: String, _ share: String, _ amount: String, indent: Double, isMuted: Bool = false) {
        // An amount is never cut: a wider one than the column pushes the share left.
        let amountWidth = max(TableColumn.amount.width(left, right), width(amount, .body))
        let shareRight = right - amountWidth - columnGap
        let nameSpace = shareRight - width("100%", .body) - columnGap - (left + indent)
        let shown = fitted(name, style: .body, space: nameSpace, width: width)
        line(.body) {
            $0.text(shown, $0.left + indent, .body, $1, isMuted: isMuted)
            $0.text(share, shareRight, .small, $1, isEndAligned: true, isMuted: true)
            $0.text(amount, $0.right, .body, $1, isEndAligned: true)
        }
    }

    private mutating func tableHeading() {
        line(.small) { flow, height in
            for (column, title) in zip(TableColumn.allCases, reportHeadings) {
                flow.text(title, column.x(flow.left, flow.right), .small, height, isEndAligned: column.isEndAligned, isMuted: true)
            }
        }
        rule(isStrong: true)
    }

    private mutating func transactions(_ rows: [ReportRowDto]) {
        // The title, the column headings and the first row stay together.
        room(ReportTextStyle.label.lineHeight + ReportTextStyle.small.lineHeight * 2 + ReportTextStyle.body.lineHeight)
        line(.label) { $0.text("Transactions", $0.left, .label, $1) }
        tableHeading()
        isInTable = true
        for row in rows { self.row(row) }
        isInTable = false
        if rows.contains(where: \.isTransfer) {
            top += gapHeight / 2
            line(.small) { $0.text(transfersNote, $0.left, .small, $1, isMuted: true) }
        }
        top += gapHeight * 3
    }

    /// One transaction; a note goes on a muted second line under the description.
    private mutating func row(_ row: ReportRowDto) {
        let who = row.counterparty?.trimmingCharacters(in: .whitespaces) ?? ""
        let description = who.isEmpty ? row.label : "\(row.label) · \(who)"
        let category = row.isTransfer ? "Transfer" : (row.category ?? "")
        let note = row.note?.trimmingCharacters(in: .whitespaces).isEmpty == false ? row.note : nil
        let single = ReportTextStyle.body.lineHeight
        room(single + (note == nil ? 0 : ReportTextStyle.small.lineHeight))
        let amount = signedText(row.amount, row.direction)
        // An amount is never cut: a wider one than its column takes the room from Account.
        let overflow = max(0, width(amount, .body) - TableColumn.amount.width(left, right))
        let date = words.day(fromIso: row.date).map(words.short) ?? row.date
        let cells = [date, description, category, row.account, amount]
        for (column, cell) in zip(TableColumn.allCases, cells) {
            let space = column.width(left, right) - (column == .account ? overflow : 0)
            let value = column.isEndAligned ? cell : fitted(cell, style: .body, space: space, width: width)
            text(value, column.x(left, right), .body, single, isEndAligned: column.isEndAligned, isMuted: row.isTransfer)
        }
        top += single
        if let note {
            let column = TableColumn.description
            let shown = fitted(note, style: .small, space: column.width(left, right), width: width)
            pages[pages.count - 1].append(.text(shown, x: column.x(left, right), baseline: top + ReportTextStyle.small.lineHeight * noteBaseline,
                                                style: .small, isEndAligned: false, isMuted: true))
            top += ReportTextStyle.small.lineHeight
        }
        rule(isStrong: false)
    }

    /// The pages, each with its footer: what the report is, and page n of m.
    func finish(_ period: ReportPeriod) -> [[ReportItem]] {
        let footer = reportPageHeight - reportPageMargin
        return pages.enumerated().map { index, page in
            page + [
                .text("Moneytrack · \(period.title)", x: left, baseline: footer, style: .small, isEndAligned: false, isMuted: true),
                .text("Page \(index + 1) of \(pages.count)", x: right, baseline: footer, style: .small, isEndAligned: true, isMuted: true),
            ]
        }
    }
}
