import Foundation

/// One what-if switch on Outlook, worded the way the design lists them.
public struct WhatIfLine: Equatable, Sendable, Identifiable {
    /// Stable across reloads for the same suggestion, so a switch keeps its state.
    public let id: String
    public let kind: WhatIfKind
    /// `Pay rent on 29 Nov`.
    public let title: String
    /// `After salary instead of the 25th`.
    public let sub: String
    /// What to hand back to the outlook when the switch is on.
    public let whatIf: WhatIfDto
}

/// The suggestions as switch rows, in the order they came.
///
/// - Parameters:
///   - suggestions: from `Ledger.whatIfSuggestions`.
///   - categories: to name the category a spend-less amount is the daily cost of.
///   - now: the moment the outlook starts, to say "this month" when a skip falls in it.
public func whatIfLines(
    _ suggestions: [WhatIfSuggestionDto],
    categories: [CategoryDto],
    now: Date,
    words: DateWords
) -> [WhatIfLine] {
    suggestions.compactMap { suggestion in
        switch suggestion.kind {
        case .payAfter:
            guard let row = suggestion.transaction, let income = suggestion.income,
                  case .shift(_, let to) = suggestion.whatIf else { return nil }
            let usual = instant(row.bookedAt)
            return WhatIfLine(
                id: "pay-after:\(row.id)",
                kind: .payAfter,
                title: "Pay \(runningText(row.label)) on \(words.short(instant(to)))",
                sub: "After \(runningText(income.label)) instead of the \(ordinalDay(usual, words))",
                whatIf: suggestion.whatIf
            )
        case .skip:
            guard let row = suggestion.transaction else { return nil }
            let on = instant(row.bookedAt)
            let when = words.calendar.isDate(on, equalTo: now, toGranularity: .month)
                ? "this month" : "in \(words.month(on))"
            return WhatIfLine(
                id: "skip:\(row.id)",
                kind: .skip,
                title: "Pause \(row.label) \(when)",
                sub: "Saves \(balanceText(row.amount)) on \(words.short(on))",
                whatIf: suggestion.whatIf
            )
        case .spendLess:
            guard case .spendLess(let accountId, let perDay) = suggestion.whatIf else { return nil }
            let category = categories.first { $0.id == suggestion.categoryId }
            return WhatIfLine(
                id: "spend-less:\(accountId):\(suggestion.categoryId ?? "")",
                kind: .spendLess,
                title: "Spend \(wholeText(perDay)) less a day",
                sub: category.map { "About what \(runningText($0.name)) costs you" } ?? "Every day in this range",
                whatIf: suggestion.whatIf
            )
        }
    }
}

/// A label as it reads mid-sentence: `Rent` becomes `rent`, but `DStv` and `GCB` keep their
/// capitals, since a second capital marks a name or an acronym rather than a sentence start.
func runningText(_ label: String) -> String {
    let letters = Array(label)
    guard let first = letters.first, first.isUppercase else { return label }
    if letters.count > 1, letters[1].isUppercase { return label }
    return first.lowercased() + String(letters.dropFirst())
}

/// The day of the month as an ordinal: `25th`.
func ordinalDay(_ date: Date, _ words: DateWords) -> String {
    let day = words.calendar.component(.day, from: date)
    let formatter = NumberFormatter()
    formatter.locale = words.calendar.locale
    formatter.numberStyle = .ordinal
    return formatter.string(from: NSNumber(value: day)) ?? String(day)
}
