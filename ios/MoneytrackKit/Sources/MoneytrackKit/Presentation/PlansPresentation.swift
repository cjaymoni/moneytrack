import Foundation

// What the budgets and forecast screens say, as plain functions of Rust's figures, matching
// `PlanText.kt` on Android where the two screens say the same thing.

private let wholeBps = 10_000
private let farPastBps = 65_535

/// Where the limit sits along a budget's track: 80% across, so spending up to 125% fits.
public let capAt = 0.8

/// A budget meter as shares of the track: `spent` hatched in ink to the limit, `past` in
/// vermilion cross-hatch beyond it.
public struct Meter: Equatable, Sendable {
    public let spent: Double
    public let past: Double
}

public func meter(usedBps: Int) -> Meter {
    let shown = min(max(usedBps, 0), wholeBps * 5 / 4)
    return Meter(
        spent: Double(min(shown, wholeBps)) / Double(wholeBps) * capAt,
        past: Double(max(shown - wholeBps, 0)) / Double(wholeBps) * capAt
    )
}

/// Where an even pace would have spending by the end of `today`: the plum tick. Days count
/// both ends, so the last day of a period sits on the limit.
public func paceAt(startsOn: String, endsOn: String, today: Date, calendar: Calendar) -> Double {
    guard let start = calendarDay(startsOn, calendar), let end = calendarDay(endsOn, calendar) else { return capAt }
    let total = (calendar.dateComponents([.day], from: start, to: end).day ?? 0) + 1
    guard total > 0 else { return capAt }
    let gone = (calendar.dateComponents([.day], from: start, to: calendar.startOfDay(for: today)).day ?? 0) + 1
    return Double(min(max(gone, 0), total)) / Double(total) * capAt
}

/// `2026-12-06` as midnight of that day in `calendar`.
public func calendarDay(_ text: String, _ calendar: Calendar) -> Date? {
    let parts = text.split(separator: "-").compactMap { Int($0) }
    guard parts.count == 3 else { return nil }
    return calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
}

/// How much of the limit is used: "85%", or "far past" once Rust stopped counting.
public func usedLabel(_ usedBps: Int) -> String { usedBps >= farPastBps ? "far past" : "\(usedBps / 100)%" }

/// The categories of one kind in the order a person should see them: each root followed by
/// its children; an orphaned child still shows, at the end.
public func ordered(_ categories: [CategoryDto], kind: CategoryKind) -> [CategoryDto] {
    let ofKind = categories.filter { $0.kind == kind }
    let childrenOf = Dictionary(grouping: ofKind.filter { $0.parentId != nil }, by: { $0.parentId! })
    var placed = Set<String>()
    var out: [CategoryDto] = []
    for root in ofKind where root.parentId == nil {
        out.append(root)
        placed.insert(root.id)
        for child in childrenOf[root.id] ?? [] {
            out.append(child)
            placed.insert(child.id)
        }
    }
    out.append(contentsOf: ofKind.filter { !placed.contains($0.id) })
    return out
}

/// The category kind that matches a direction of money.
public func kindFor(_ direction: Direction) -> CategoryKind { direction == .in ? .income : .expense }

/// The letter engraved in a category's seal.
public func sealInitial(_ name: String) -> String {
    name.trimmingCharacters(in: .whitespaces).first.map { String($0).uppercased() } ?? "·"
}
