import Foundation

/// The reader's zone as the table Rust reads local dates from, as `ZoneTables.kt` builds it.
///
/// Rust ships no zone database; the phone already has one. A zone that never shifts (Ghana's)
/// crosses as its one offset. Any other crosses as the offset at the start of the window,
/// every change within it, and the window it claims, so a question about a date outside it
/// is refused in Rust rather than answered wrongly.
enum ZoneTable {
    /// How far either side of the dates asked about a table claims to be complete.
    private static let margin: TimeInterval = 2 * 24 * 60 * 60

    static func make(timeZone: TimeZone, from first: Date, through last: Date) -> ZoneDto {
        let start = first.addingTimeInterval(-margin)
        let end = last.addingTimeInterval(margin)
        let base = Int32(timeZone.secondsFromGMT(for: start))
        var transitions: [ZoneTransitionDto] = []
        var cursor = start
        while let next = timeZone.nextDaylightSavingTimeTransition(after: cursor), next <= end {
            transitions.append(ZoneTransitionDto(at: Ledger.wire.string(from: next), offsetSeconds: Int32(timeZone.secondsFromGMT(for: next))))
            cursor = next
        }
        if transitions.isEmpty && timeZone.nextDaylightSavingTimeTransition(after: start) == nil {
            return ZoneDto(baseOffsetSeconds: base, transitions: [], coversFrom: nil, coversThrough: nil)
        }
        return ZoneDto(
            baseOffsetSeconds: base,
            transitions: transitions,
            coversFrom: Ledger.wire.string(from: start),
            coversThrough: Ledger.wire.string(from: end)
        )
    }
}
