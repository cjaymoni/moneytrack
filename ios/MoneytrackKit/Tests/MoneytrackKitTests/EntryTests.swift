import XCTest
@testable import MoneytrackKit

/// A new entry's details: the defaults that keep the fast path fast, and what is refused.
final class EntryTests: XCTestCase {
    private var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "Africa/Accra")!
        return calendar
    }

    private func at(_ text: String) -> Date { ISO8601DateFormatter().date(from: text)! }

    private func check(_ amount: String = "12.50", details: EntryDetails = EntryDetails(), fallback: String? = "Transport",
                       isMove: Bool = false, now: Date? = nil) -> EntryCheck {
        checkEntry(amount: amount, currency: "GHS", details: details, fallbackLabel: fallback, isMove: isMove,
                   now: now ?? at("2026-12-06T09:30:00Z"), calendar: calendar)
    }

    func testTheFastPathIsLabelledWithTheCategoryAndBookedNow() {
        let now = at("2026-12-06T09:30:00Z")
        XCTAssertEqual(check(now: now), .ready(CheckedEntry(minorUnits: 1250, label: "Transport", counterparty: nil,
                                                            bookedAt: now, status: .confirmed)))
    }

    func testTypedWordsWinOverTheCategoryAndBlankOnesDoNot() {
        guard case .ready(let entry) = check(details: EntryDetails(label: "  Trotro to Madina ", counterparty: " Kofi ")) else {
            return XCTFail("expected ready")
        }
        XCTAssertEqual(entry.label, "Trotro to Madina")
        XCTAssertEqual(entry.counterparty, "Kofi")
        guard case .ready(let blank) = check(details: EntryDetails(label: "   ", counterparty: "  ")) else {
            return XCTFail("expected ready")
        }
        XCTAssertEqual(blank.label, "Transport")
        XCTAssertNil(blank.counterparty)
    }

    func testAMoveCarriesNoCounterparty() {
        guard case .ready(let entry) = check(details: EntryDetails(counterparty: "Ama"), fallback: "To GCB current", isMove: true) else {
            return XCTFail("expected ready")
        }
        XCTAssertEqual(entry.label, "To GCB current")
        XCTAssertNil(entry.counterparty)
    }

    func testAnEntryWithNoWordsAndNoCategoryOrABadAmountIsRefused() {
        XCTAssertEqual(check(fallback: nil), .refused("Say what it was, like “Trotro”, or pick a category."))
        XCTAssertEqual(check("0"), .refused("Enter an amount above zero."))
        guard case .refused = check("12,50") else { return XCTFail("a comma is not read") }
    }

    func testAnotherDayIsBookedAtMiddayAndADayAheadIsStillToHappen() {
        let now = at("2026-12-06T09:30:00Z")
        let tomorrow = EntryDetails().dated(at("2026-12-07T08:00:00Z"), today: now, calendar: calendar)
        XCTAssertTrue(tomorrow.isExpected)
        guard case .ready(let ahead) = check(details: tomorrow, now: now) else { return XCTFail("expected ready") }
        XCTAssertEqual(ahead.bookedAt, at("2026-12-07T12:00:00Z"))
        XCTAssertEqual(ahead.status, .pending)

        let yesterday = tomorrow.dated(at("2026-12-05T20:00:00Z"), today: now, calendar: calendar)
        XCTAssertFalse(yesterday.isExpected, "a day already here is settled again")
        guard case .ready(let past) = check(details: yesterday, now: now) else { return XCTFail("expected ready") }
        XCTAssertEqual(past.bookedAt, at("2026-12-05T12:00:00Z"))
        XCTAssertEqual(past.status, .confirmed)
    }

    func testTodayPickedByHandStillMeansNow() {
        let now = at("2026-12-06T09:30:00Z")
        let today = EntryDetails().dated(at("2026-12-06T01:00:00Z"), today: now, calendar: calendar)
        guard case .ready(let entry) = check(details: today, now: now) else { return XCTFail("expected ready") }
        XCTAssertEqual(entry.bookedAt, now)
    }

    func testASuggestionIsAskedOnlyWithWordsAndSaysWhy() {
        XCTAssertNil(EntryDetails(label: "  ").suggestionQuery)
        XCTAssertEqual(EntryDetails(label: "", counterparty: "Melcom").suggestionQuery, SuggestionQuery(label: "", counterparty: "Melcom"))

        let sync = SyncMetaDto(createdAt: "2026-12-01T00:00:00Z", updatedAt: "2026-12-01T00:00:00Z", deletedAt: nil, deviceId: "d")
        let food = CategoryDto(id: "c1", name: "Food & groceries", parentId: nil, kind: .expense, icon: nil, isSystem: false,
                               sortOrder: 0, sync: sync)
        let verdict = { (basis: VerdictBasis, id: String?) in
            CategorisationDto(categoryId: id, basis: basis, sourceId: nil, confidenceBps: 0, skippedRules: [])
        }
        XCTAssertEqual(suggestion(from: verdict(.history, "c1"), categories: [food]),
                       CategorySuggestion(categoryId: "c1", reason: "Food & groceries, as you filed it last time."))
        XCTAssertEqual(suggestion(from: verdict(.rule, "c1"), categories: [food])?.reason, "Food & groceries, from a rule you set.")
        XCTAssertNil(suggestion(from: verdict(.history, "gone"), categories: [food]))
        XCTAssertNil(suggestion(from: verdict(.unmatched, nil), categories: [food]))
    }
}

/// Sorting rows filed under nothing, a payee at a time.
final class SortTests: XCTestCase {
    private let sync = SyncMetaDto(createdAt: "2026-11-01T00:00:00Z", updatedAt: "2026-11-01T00:00:00Z", deletedAt: nil, deviceId: "d")

    private func row(_ id: String, _ at: String, label: String, counterparty: String? = nil, _ direction: Direction = .out) -> TransactionDto {
        TransactionDto(id: id, accountId: "momo", direction: direction, amount: MoneyDto(minorUnits: 1_000, currency: "GHS"), bookedAt: at,
                       categoryId: nil, label: label, counterparty: counterparty, note: nil, status: .confirmed, source: .manual,
                       sourceRef: nil, externalId: nil, recurringId: nil, transferId: nil, counted: nil, sync: sync)
    }

    func testRowsGroupByPayeeIgnoringCaseAndSpaceButNeverAcrossDirections() {
        let groups = groupByPayee([
            row("a", "2026-11-01T09:00:00Z", label: "POS", counterparty: "melcom "),
            row("b", "2026-11-03T09:00:00Z", label: "POS", counterparty: "Melcom"),
            row("c", "2026-11-02T09:00:00Z", label: "Bolt"),
            row("d", "2026-11-04T09:00:00Z", label: "Refund", counterparty: "Melcom", .in),
        ])
        XCTAssertEqual(groups.map(\.payee), ["Melcom", "Bolt", "Melcom"])
        XCTAssertEqual(groups[0].rows.map(\.id), ["b", "a"], "newest first, spelled as the newest row")
        XCTAssertEqual(groups[0].lesson, LessonDto(matchedField: .counterparty, pattern: "Melcom"))
        XCTAssertEqual(groups[1].field, .label)
        XCTAssertEqual(groups[2].direction, .in)
        XCTAssertEqual(groupSummary(groups[0]), "2 transactions · money out")
        XCTAssertEqual(groupSummary(groups[2]), "1 transaction · money in")
    }

    func testNothingToSortIsNoGroups() {
        XCTAssertEqual(groupByPayee([]), [])
    }
}
