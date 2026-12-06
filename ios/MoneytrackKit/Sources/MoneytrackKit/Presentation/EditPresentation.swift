import Foundation

/// What tapping a ledger row opens. Each kind of row is changed its own way, because each
/// kind means something different in the ledger.
public enum RowOpening: Equatable, Sendable {
    /// An ordinary row: the entry sheet, filled in, to change or delete.
    case edit
    /// One side of a move between the person's own accounts: settled or deleted as a pair.
    case move(transferId: String)
    /// A balance correction: its amount follows from the count, so it is undone, not edited.
    case correction
}

/// How a tap on `row` is answered.
public func opening(for row: TransactionDto) -> RowOpening {
    if let transferId = row.transferId { return .move(transferId: transferId) }
    if row.source == .adjustment || row.counted != nil { return .correction }
    return .edit
}

/// An existing row laid out the way the entry sheet holds a new one, so the same fields and
/// the same checks serve both.
public struct EntryDraft: Equatable, Sendable {
    /// The amount as a person would type it: digits and the currency's own decimal places.
    public let amount: String
    public let direction: Direction
    public let categoryId: String?
    public let details: EntryDetails

    public init(amount: String, direction: Direction, categoryId: String?, details: EntryDetails) {
        self.amount = amount
        self.direction = direction
        self.categoryId = categoryId
        self.details = details
    }
}

/// `row` as the entry sheet's fields. The day is always set, so saving without touching it
/// keeps the row on its own day.
public func entryDraft(from row: TransactionDto) -> EntryDraft {
    EntryDraft(
        amount: row.amount.plainText,
        direction: row.direction,
        categoryId: row.categoryId,
        details: EntryDetails(
            label: row.label,
            counterparty: row.counterparty ?? "",
            day: instant(row.bookedAt),
            isExpected: row.status == .pending
        )
    )
}

/// When an edited row is booked. Left on its own day it keeps its exact moment, so it does
/// not jump to the top or bottom of that day; moved to another day it takes the new day's
/// moment, as a new entry would.
public func editedMoment(original: Date, checked: Date, calendar: Calendar) -> Date {
    calendar.isDate(original, inSameDayAs: checked) ? original : checked
}

/// What the delete confirmation asks, naming the row so the person knows which one goes.
public func deleteQuestion(label: String, amount: String) -> String {
    "Delete \(label), \(amount)?"
}

/// What the delete confirmation says underneath: what happens to the balance.
public func deleteConsequence(isPlanned: Bool) -> String {
    isPlanned
        ? "It comes out of the outlook. A repeating payment keeps its other dates."
        : "It comes out of the ledger and the balance changes to match."
}
