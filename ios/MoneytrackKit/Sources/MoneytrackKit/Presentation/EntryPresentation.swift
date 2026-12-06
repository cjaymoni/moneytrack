import Foundation

/// The details of a new entry beyond the amount and the seal: what it was, who with, the
/// day, and whether it has happened yet.
///
/// The fast path stays amount, seal, save. Every detail here has a default that is right for
/// that path: no words means the category's name, no day means now, and an entry is settled
/// unless it is dated ahead or switched to still to happen.
public struct EntryDetails: Equatable, Sendable {
    public var label = ""
    public var counterparty = ""
    /// The day it happened or is expected to; `nil` until the person picks one, meaning
    /// whichever day it is when the entry is saved, not the day the sheet opened.
    public var day: Date?
    /// Still to happen: written as pending, so the outlook counts it and the balance does not.
    public var isExpected = false

    public init(label: String = "", counterparty: String = "", day: Date? = nil, isExpected: Bool = false) {
        self.label = label
        self.counterparty = counterparty
        self.day = day
        self.isExpected = isExpected
    }

    /// Moves the entry to `day`. A day still to come makes it expected and a day already here
    /// makes it settled; the switch stays the person's to change afterwards.
    public func dated(_ day: Date, today: Date, calendar: Calendar) -> EntryDetails {
        var next = self
        next.day = day
        next.isExpected = calendar.startOfDay(for: day) > calendar.startOfDay(for: today)
        return next
    }

    /// What a category suggestion is asked about: nothing until there are words to go on.
    public var suggestionQuery: SuggestionQuery? {
        let words = label.trimmingCharacters(in: .whitespacesAndNewlines)
        let who = counterparty.trimmingCharacters(in: .whitespacesAndNewlines)
        if words.isEmpty && who.isEmpty { return nil }
        return SuggestionQuery(label: words, counterparty: who.isEmpty ? nil : who)
    }
}

/// The words a category suggestion is read from.
public struct SuggestionQuery: Equatable, Hashable, Sendable {
    public let label: String
    public let counterparty: String?
}

/// A category the core proposed for the words typed, and the line that says why.
public struct CategorySuggestion: Equatable, Sendable {
    public let categoryId: String
    public let reason: String
}

/// Turns the core's verdict into a suggestion a person can read, or `nil` with nothing to
/// propose. A verdict naming a category no longer in `categories` proposes nothing rather
/// than a seal that is not there.
public func suggestion(from verdict: CategorisationDto, categories: [CategoryDto]) -> CategorySuggestion? {
    guard let id = verdict.categoryId, let category = categories.first(where: { $0.id == id }) else { return nil }
    switch verdict.basis {
    case .history: return CategorySuggestion(categoryId: id, reason: "\(category.name), as you filed it last time.")
    case .rule: return CategorySuggestion(categoryId: id, reason: "\(category.name), from a rule you set.")
    // Neither reaches a row being typed: nothing states a category outright, and an
    // unmatched verdict has no category.
    case .explicit, .unmatched: return nil
    }
}

/// An entry checked and ready to write.
public struct CheckedEntry: Equatable, Sendable {
    public let minorUnits: Int64
    public let label: String
    public let counterparty: String?
    public let bookedAt: Date
    public let status: TxStatus
}

/// The verdict on an entry: ready to write, or the one thing to fix first.
public enum EntryCheck: Equatable, Sendable {
    case ready(CheckedEntry)
    case refused(String)
}

/// Checks an entry against `currency`, reading the amount in Rust.
///
/// With no words of its own the entry is labelled `fallbackLabel`: the category's name, or
/// "To" the account for a move. Making someone type "Transport" under the Transport seal they
/// just pressed is the slow path. A move takes no counterparty.
public func checkEntry(
    amount: String,
    currency: String,
    details: EntryDetails,
    fallbackLabel: String?,
    isMove: Bool,
    now: Date,
    calendar: Calendar
) -> EntryCheck {
    let minorUnits: Int64
    switch positiveAmount(amount, currency: currency) {
    case .refused(let problem): return .refused(problem)
    case .read(let read): minorUnits = read
    }
    let typed = details.label.trimmingCharacters(in: .whitespacesAndNewlines)
    let label = typed.isEmpty ? (fallbackLabel ?? "") : typed
    if label.isEmpty { return .refused("Say what it was, like “Trotro”, or pick a category.") }
    let who = details.counterparty.trimmingCharacters(in: .whitespacesAndNewlines)
    return .ready(CheckedEntry(
        minorUnits: minorUnits,
        label: label,
        counterparty: isMove || who.isEmpty ? nil : who,
        bookedAt: bookedAt(details.day ?? now, now: now, calendar: calendar),
        status: details.isExpected ? .pending : .confirmed
    ))
}

/// The instant to book a row at, from the day the person picked.
///
/// Today means now, so two entries typed today keep the order they were typed in. Any other
/// day is midday there: far enough from midnight that no clock change moves it onto a
/// neighbouring date.
public func bookedAt(_ day: Date, now: Date, calendar: Calendar) -> Date {
    if calendar.isDate(day, inSameDayAs: now) { return now }
    return calendar.date(bySettingHour: noonHour, minute: 0, second: 0, of: day) ?? day
}

private let noonHour = 12
