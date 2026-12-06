import XCTest
@testable import MoneytrackKit

/// Outlook's what-if switches, worded as the design lists them.
final class WhatIfTests: XCTestCase {
    private var words: DateWords {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return DateWords(calendar: calendar)
    }

    private let sync = SyncMetaDto(createdAt: "2026-11-01T00:00:00Z", updatedAt: "2026-11-01T00:00:00Z", deletedAt: nil, deviceId: "d")
    /// Thursday 10 November 2026, noon UTC.
    private let now = ISO8601DateFormatter().date(from: "2026-11-10T12:00:00Z")!

    private func cedis(_ minor: Int64) -> MoneyDto { MoneyDto(minorUnits: minor, currency: "GHS") }

    private func planned(_ id: String, _ label: String, _ at: String, _ direction: Direction, _ minor: Int64) -> TransactionDto {
        TransactionDto(id: id, accountId: "momo", direction: direction, amount: cedis(minor), bookedAt: at,
                       categoryId: nil, label: label, counterparty: nil, note: nil, status: .pending, source: .recurring,
                       sourceRef: nil, externalId: nil, recurringId: nil, transferId: nil, counted: nil, sync: sync)
    }

    private func category(_ id: String, _ name: String) -> CategoryDto {
        CategoryDto(id: id, name: name, parentId: nil, kind: .expense, icon: nil, isSystem: false, sortOrder: 0, sync: sync)
    }

    func testPayingAfterNamesTheNewDayAndTheIncomeItFollows() {
        let rent = planned("rent", "Rent", "2026-11-25T09:00:00Z", .out, 140_000)
        let salary = planned("salary", "Salary", "2026-11-28T09:00:00Z", .in, 450_000)
        let suggestion = WhatIfSuggestionDto(kind: .payAfter, transaction: rent, income: salary, categoryId: nil,
                                             whatIf: .shift(transactionId: "rent", to: "2026-11-29T09:00:00Z"))

        let lines = whatIfLines([suggestion], categories: [], now: now, words: words)

        XCTAssertEqual(lines.map(\.title), ["Pay rent on 29 Nov"])
        XCTAssertEqual(lines.map(\.sub), ["After salary instead of the 25th"])
        XCTAssertEqual(lines.first?.whatIf, suggestion.whatIf)
    }

    func testPausingSaysThisMonthOnlyWhenTheRowFallsInIt() {
        let dstv = planned("dstv", "DStv", "2026-11-26T09:00:00Z", .out, 16_000)
        let later = planned("gym", "Gym", "2026-12-03T09:00:00Z", .out, 25_000)
        let suggestions = [dstv, later].map {
            WhatIfSuggestionDto(kind: .skip, transaction: $0, income: nil, categoryId: nil, whatIf: .skip(transactionId: $0.id))
        }

        let lines = whatIfLines(suggestions, categories: [], now: now, words: words)

        XCTAssertEqual(lines.map(\.title), ["Pause DStv this month", "Pause Gym in December"])
        XCTAssertEqual(lines.map(\.sub), ["Saves 160.00 on 26 Nov", "Saves 250.00 on 3 Dec"])
    }

    func testSpendingLessNamesTheCategoryItCosts() {
        let suggestion = WhatIfSuggestionDto(kind: .spendLess, transaction: nil, income: nil, categoryId: "eat",
                                             whatIf: .spendLess(accountId: "momo", perDay: cedis(2_000)))

        let named = whatIfLines([suggestion], categories: [category("eat", "Eating out")], now: now, words: words)
        let unnamed = whatIfLines([suggestion], categories: [], now: now, words: words)

        XCTAssertEqual(named.map(\.title), ["Spend 20 less a day"])
        XCTAssertEqual(named.map(\.sub), ["About what eating out costs you"])
        XCTAssertEqual(unnamed.map(\.sub), ["Every day in this range"])
    }

    func testASuggestionMissingWhatItNeedsIsLeftOut() {
        let broken = WhatIfSuggestionDto(kind: .payAfter, transaction: nil, income: nil, categoryId: nil,
                                         whatIf: .skip(transactionId: "x"))

        XCTAssertTrue(whatIfLines([broken], categories: [], now: now, words: words).isEmpty)
    }

    func testLabelsKeepTheirCapitalsWhenTheyAreNames() {
        XCTAssertEqual(runningText("Rent"), "rent")
        XCTAssertEqual(runningText("DStv"), "DStv")
        XCTAssertEqual(runningText("GCB salary"), "GCB salary")
        XCTAssertEqual(runningText("R"), "r")
        XCTAssertEqual(runningText(""), "")
        XCTAssertEqual(runningText("école"), "école")
    }
}
