import Foundation

// What the insights screens say, as plain functions of Rust's figures, so the words are
// tested without a screen. The wording is Android's, word for word.

/// The month-by-month ranges a person can pick, and the one shown first.
public let trendRanges = [6, 12]
public let defaultTrendRange = 6

/// Whether nothing came in or went out in any month of a trend.
public func isQuiet(_ trend: TrendDto) -> Bool {
    trend.months.allSatisfy { $0.income.minorUnits == 0 && $0.spending.minorUnits == 0 }
}

/// The picked month's figures under the chart, standing in for a hover card.
public func monthFigures(_ month: TrendMonthDto, currency: String, words: DateWords) -> String {
    "\(monthName(month, words)): \(balanceText(month.income)) \(currency) in, "
        + "\(balanceText(month.spending)) \(currency) out, \(balanceText(month.net)) \(currency) difference."
}

/// What a screen reader says for a month's column.
public func monthSpoken(_ month: TrendMonthDto, currency: String, words: DateWords) -> String {
    "\(monthName(month, words)): money in \(balanceText(month.income)) \(currency), money out \(balanceText(month.spending)) \(currency)"
}

/// `November 2026` for a trend's month.
public func monthName(_ month: TrendMonthDto, _ words: DateWords) -> String {
    words.month(fromIso: month.month).map(words.monthYear) ?? month.month
}

/// The day the most left on, the first of equals. Compared by amount, not by bar height:
/// heights are rounded to the scale and are for drawing only.
public func biggestDay(_ daily: DailyDto) -> DayDto? {
    daily.days.filter { $0.spending.minorUnits > 0 }.reduce(nil) { best, day in
        guard let best else { return day }
        return day.spending.minorUnits > best.spending.minorUnits ? day : best
    }
}

/// A month's spending in a sentence, or `nil` when nothing was spent: `120.00 GHS in all, on
/// 4 days. The most was 50.00 on Tuesday 3 November.`
public func dailySummary(_ daily: DailyDto, words: DateWords) -> String? {
    guard let biggest = biggestDay(daily) else { return nil }
    let spendingDays = daily.days.filter { $0.spending.minorUnits > 0 }.count
    let dayWord = spendingDays == 1 ? "day" : "days"
    let on = words.day(fromIso: biggest.date).map(words.weekdayDayMonth) ?? biggest.date
    return "\(balanceText(daily.total)) \(daily.currency) in all, on \(spendingDays) \(dayWord). "
        + "The most was \(balanceText(biggest.spending)) on \(on)."
}

/// One row of a category split: a top-level line, or a part inside one.
public struct ShareLine: Equatable, Identifiable, Sendable {
    public let id: String
    public let name: String
    /// Filed under no category, shown quieter.
    public let isUnnamed: Bool
    public let share: ShareDto
    public let total: MoneyDto
    public let isPart: Bool
}

/// A side of the month as rows: each category, then its parts. A parent's own filings show
/// as "…, other" beside its children, so the children add up to it.
public func shareLines(_ side: SideDto) -> [ShareLine] {
    side.lines.flatMap { line -> [ShareLine] in
        let id = line.categoryId ?? "none"
        let name = line.name ?? "No category"
        var rows = [ShareLine(id: id, name: name, isUnnamed: line.categoryId == nil, share: line.share, total: line.total, isPart: false)]
        rows += line.children.map {
            ShareLine(id: "\(id)/\($0.categoryId)", name: $0.name, isUnnamed: false, share: $0.share, total: $0.total, isPart: true)
        }
        if !line.children.isEmpty && line.own.minorUnits != 0 {
            rows.append(ShareLine(id: "\(id)/own", name: "\(name), other", isUnnamed: false, share: line.ownShare, total: line.own, isPart: true))
        }
        return rows
    }
}
