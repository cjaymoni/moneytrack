import Foundation

/// The most rows one filing may carry; Rust refuses more.
public let mostFiled = 500

/// Rows filed under nothing with one payee and one direction, sorted together.
public struct PayeeGroup: Equatable, Identifiable, Sendable {
    /// Direction, field and payee, lower-cased: what makes two rows the same group.
    public let id: String
    /// The payee as the newest row spells it.
    public let payee: String
    /// Whether the payee is the counterparty or, lacking one, the label.
    public let field: MatchedField
    public let direction: Direction
    /// Newest first.
    public let rows: [TransactionDto]

    /// What filing this group teaches, so future rows from the payee are filed the same way.
    public var lesson: LessonDto { LessonDto(matchedField: field, pattern: payee) }
}

/// The uncategorised rows grouped by who they were with: the counterparty, or the label when
/// there is none, ignoring case and the space around it, never mixing money in with money
/// out. Biggest groups first, then by payee.
public func groupByPayee(_ rows: [TransactionDto]) -> [PayeeGroup] {
    let grouped = Dictionary(grouping: rows) { row -> String in
        let (payee, field) = payeeOf(row)
        return "\(row.direction)|\(field)|\(payee.lowercased(with: groupingLocale))"
    }
    return grouped
        .map { key, members in
            let newestFirst = members.sorted { instant($0.bookedAt) > instant($1.bookedAt) }
            let newest = newestFirst[0]
            let (payee, field) = payeeOf(newest)
            return PayeeGroup(id: key, payee: payee, field: field, direction: newest.direction, rows: newestFirst)
        }
        .sorted { left, right in
            if left.rows.count != right.rows.count { return left.rows.count > right.rows.count }
            let (a, b) = (left.payee.lowercased(with: groupingLocale), right.payee.lowercased(with: groupingLocale))
            return a != b ? a < b : left.id < right.id
        }
}

/// `3 transactions · money out`.
public func groupSummary(_ group: PayeeGroup) -> String {
    let noun = group.rows.count == 1 ? "transaction" : "transactions"
    return "\(group.rows.count) \(noun) · \(group.direction == .out ? "money out" : "money in")"
}

/// The same lower-casing on every phone, whatever its language, so groups never split.
private let groupingLocale = Locale(identifier: "en_GB")

private func payeeOf(_ row: TransactionDto) -> (String, MatchedField) {
    let counterparty = row.counterparty?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    if !counterparty.isEmpty { return (counterparty, .counterparty) }
    return (row.label.trimmingCharacters(in: .whitespacesAndNewlines), .label)
}
