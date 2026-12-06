import Foundation

// Presentation, and only presentation, matching `Format.kt` on Android string for string.
//
// Nothing here adds, scales or rounds an amount: `mt-core` decides where the decimal point
// goes and writes the figure; this file only places the thousands commas and picks the sign
// a direction prints.

/// The real minus sign, so a negative figure lines up with the tabular digits beside it.
public let minusSign = "−"

/// Groups the whole part of a rendered amount in threes: `"-12500.00"` → `"−12,500.00"`.
/// Text that is not the shape `mt-core` writes comes back as it was rather than guessed at.
public func grouped(_ rendered: String) -> String {
    var body = Substring(rendered)
    let isNegative = body.hasPrefix("-")
    if isNegative { body = body.dropFirst() }
    let parts = body.split(separator: ".", maxSplits: 1, omittingEmptySubsequences: false)
    guard let whole = parts.first, !whole.isEmpty, whole.allSatisfy(\.isASCIIDigit) else { return rendered }
    if parts.count == 2 && (parts[1].isEmpty || !parts[1].allSatisfy(\.isASCIIDigit)) { return rendered }
    var groupedWhole = ""
    for (index, digit) in whole.enumerated() {
        if index > 0 && (whole.count - index) % 3 == 0 { groupedWhole.append(",") }
        groupedWhole.append(digit)
    }
    let fraction = parts.count == 2 ? "." + parts[1] : ""
    return (isNegative ? minusSign : "") + groupedWhole + fraction
}

private extension Character {
    var isASCIIDigit: Bool { ("0"..."9").contains(self) }
}

/// A balance, grouped, carrying its own sign.
public func balanceText(_ money: MoneyDto) -> String { grouped(money.plainText) }

/// A row's amount with its direction's sign: money in is `+`, money out is `−`. The stored
/// amount is always positive, so this picks a prefix from a word; it never negates.
public func signedText(_ amount: MoneyDto, _ direction: Direction) -> String {
    (direction == .in ? "+" : minusSign) + grouped(amount.plainText)
}

/// Whether a balance is below zero: a sign read off the figure, not a sum.
public func isNegative(_ money: MoneyDto) -> Bool { money.minorUnits < 0 }

/// What each kind of account is called on screen.
public func kindName(_ kind: AccountKind) -> String {
    switch kind {
    case .cash: return "Cash"
    case .momo: return "Mobile money"
    case .bank: return "Bank"
    case .card: return "Card"
    }
}

/// Dates on the reader's own clock, in the app's UK English wording.
public struct DateWords: Sendable {
    public let calendar: Calendar

    public init(calendar: Calendar = .current) {
        var fixed = calendar
        fixed.locale = Locale(identifier: "en_GB")
        self.calendar = fixed
    }

    private func format(_ date: Date, _ pattern: String) -> String {
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.locale = calendar.locale
        formatter.timeZone = calendar.timeZone
        formatter.dateFormat = pattern
        return formatter.string(from: date)
    }

    /// The date gutter: `10 NOV`.
    public func gutter(_ date: Date) -> String { format(date, "dd MMM").uppercased(with: calendar.locale) }

    /// The day spelled out: `Tuesday 10 November 2026`.
    public func long(_ date: Date) -> String { format(date, "EEEE d MMMM yyyy") }

    /// A day in running text: `10 November`.
    public func dayMonth(_ date: Date) -> String { format(date, "d MMMM") }

    /// The field's date line: `Thursday 10 November`.
    public func weekdayDayMonth(_ date: Date) -> String { format(date, "EEEE d MMMM") }

    /// A day head in the ledger: `Tuesday 8 Nov`.
    public func dayHead(_ date: Date) -> String { format(date, "EEEE d MMM") }

    /// A short day: `8 Nov`.
    public func short(_ date: Date) -> String { format(date, "d MMM") }

    /// A weekday's name: `Friday`.
    public func weekday(_ date: Date) -> String { format(date, "EEEE") }

    /// A calendar day as the store reads days: `2026-12-06`.
    public func isoDay(_ date: Date) -> String { format(date, "yyyy-MM-dd") }

    /// A month's name: `November`.
    public func month(_ date: Date) -> String { format(date, "MMMM") }

    /// A month in running text: `November 2026`.
    public func monthYear(_ date: Date) -> String { format(date, "MMMM yyyy") }

    /// A month's short name for a chart's axis: `Nov`.
    public func monthShort(_ date: Date) -> String { format(date, "MMM") }

    /// A calendar day from the store's `2026-11-03`, at midday on this calendar.
    public func day(fromIso text: String) -> Date? { parse(text, "yyyy-MM-dd") }

    /// A month from the store's `2026-11`, at its first day.
    public func month(fromIso text: String) -> Date? { parse(text, "yyyy-MM") }

    private func parse(_ text: String, _ pattern: String) -> Date? {
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = calendar.timeZone
        formatter.dateFormat = pattern
        guard let start = formatter.date(from: text) else { return nil }
        return calendar.date(byAdding: .hour, value: 12, to: start)
    }

    /// A time of day: `09:38`.
    public func time(_ date: Date) -> String { format(date, "HH:mm") }
}

/// Reads the store's RFC 3339 instants. A malformed one is a bug in the store, so it fails loudly.
public func instant(_ wire: String) -> Date {
    let fractional = ISO8601DateFormatter()
    fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    if let date = fractional.date(from: wire) { return date }
    let plain = ISO8601DateFormatter()
    plain.formatOptions = [.withInternetDateTime]
    guard let date = plain.date(from: wire) else { preconditionFailure("the store wrote an instant that is not RFC 3339: \(wire)") }
    return date
}
