import Foundation

/// How long ahead the ledger lists expected rows, as on Android.
public let ledgerAheadDays = 45

/// How a settled row got here, as `RowMark` on Android.
public enum RowMark: String, Sendable {
    case byHand = "By hand"
    case imported = "Imported"
    case checked = "Checked"
    case adjustment = "Adjustment"
    case confirmed = "Confirmed"

    /// Whether a person checked the row against something the app read for them: the gold
    /// thread and the gold proof word, rather than the quiet by-hand register.
    public var isStamp: Bool { self == .imported || self == .checked }

    static func of(_ source: TxSource) -> RowMark {
        switch source {
        case .manual: return .byHand
        case .csv, .ofx: return .imported
        case .sms, .receipt: return .checked
        case .adjustment: return .adjustment
        case .recurring: return .confirmed
        }
    }
}

/// What runs down a row's thread lane: DESIGN.md's signature.
public enum ThreadMark: Sendable {
    case checked, byHand, planned, waiting, none
}

/// A category's name with its parent's, as a chip names it: `Food · Groceries`.
public func fullName(_ category: CategoryDto, _ byId: [String: CategoryDto]) -> String {
    guard let parentId = category.parentId, let parent = byId[parentId] else { return category.name }
    return "\(parent.name) · \(category.name)"
}

/// The weave grows in this many visible steps.
public let weaveSteps = 7

/// How much of the thread shows at `progress` through the weave: CSS's `steps(7, end)`.
public func wovenFraction(_ progress: Double) -> Double {
    let clamped = min(max(progress, 0), 1)
    if clamped >= 1 { return 1 }
    return (clamped * Double(weaveSteps)).rounded(.down) / Double(weaveSteps)
}

/// A waiting line is picked out by its id, so a sheet can be driven by the line itself.
extension InboxLineDto: Identifiable {}
extension CategoryDto: Identifiable {}

extension BudgetViewDto: Identifiable {
    public var id: String { budget.id }
}

extension RecurringViewDto: Identifiable {
    public var id: String { rule.id }
}
