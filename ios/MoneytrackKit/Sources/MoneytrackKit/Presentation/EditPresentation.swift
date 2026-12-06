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

/// What saving a changed row writes: every field `Ledger.editTransaction` takes.
public struct EditRequest: Equatable, Sendable {
    public let transactionId: String
    public let direction: Direction
    public let minorUnits: Int64
    public let currency: String
    public let label: String
    public let bookedAt: Date
    public let status: TxStatus
    public let counterparty: String?
    public let categoryId: String?
    /// Carried over unchanged: no screen edits a note yet, and writing nil would erase one.
    public let note: String?
    /// The row's version when it was opened, so a change made meanwhile is not overwritten.
    public let expectedUpdatedAt: String
}

/// The verdict on a changed row: ready to write, or the one thing to fix first.
public enum EditCheck: Equatable, Sendable {
    case ready(EditRequest)
    case refused(String)
}

/// Checks a changed row the way a new entry is checked, then keeps what an edit must keep:
/// the row's currency, its note, its moment when its day is unchanged, and the version it
/// was opened at.
///
/// - Parameters:
///   - row: the row as it was when the sheet opened.
///   - amount, direction, categoryId, details: what the sheet holds now.
///   - fallbackLabel: what the row is called with no words of its own, usually the category.
public func editRequest(
    row: TransactionDto,
    amount: String,
    direction: Direction,
    categoryId: String?,
    details: EntryDetails,
    fallbackLabel: String?,
    now: Date,
    calendar: Calendar
) -> EditCheck {
    let currency = row.amount.currency
    switch checkEntry(amount: amount, currency: currency, details: details, fallbackLabel: fallbackLabel,
                      isMove: false, now: now, calendar: calendar) {
    case .refused(let problem):
        return .refused(problem)
    case .ready(let entry):
        return .ready(EditRequest(
            transactionId: row.id,
            direction: direction,
            minorUnits: entry.minorUnits,
            currency: currency,
            label: entry.label,
            bookedAt: editedMoment(original: instant(row.bookedAt), checked: entry.bookedAt, calendar: calendar),
            status: entry.status,
            counterparty: entry.counterparty,
            categoryId: categoryId,
            note: row.note,
            expectedUpdatedAt: row.sync.updatedAt
        ))
    }
}

/// What to say when changing or deleting a row failed: that it is gone, or changed while it
/// was open, when it is; the store's own reason, when it refused; otherwise `fallback`.
public func entryRefusal(_ error: Error, _ fallback: String) -> String {
    switch error as? StoreError {
    case .NotFound: return entryGone
    case .Conflict: return entryChanged
    default: return refusalOr(error, fallback)
    }
}

/// Said when the row changed while it was open, here or by sync. The sheet has just taken the
/// row as it now stands, so saving again is a choice made knowing, not a blind overwrite.
public let entryChanged = "This entry changed while it was open. What you typed is still here: save again to keep it, or close to keep the other change."

/// What saving a changed row came to.
public enum EditOutcome: Equatable, Sendable {
    /// Written; the row as it now stands.
    case saved(TransactionDto)
    /// The row changed while it was open. Here it is as it now stands, for the sheet to hold
    /// in place of the copy it opened with, so a second save is made over what is there now.
    case changed(TransactionDto)
    /// Not written, and why, in words for the sheet.
    case refused(String)
}

/// Said when the row being changed was deleted elsewhere, here or on another device.
public let entryGone = "This entry is no longer in the ledger. Close this to see the ledger as it is now."
