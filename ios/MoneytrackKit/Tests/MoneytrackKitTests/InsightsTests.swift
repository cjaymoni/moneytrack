import XCTest
@testable import MoneytrackKit

/// What the spending and trends screens say about Rust's figures.
final class InsightsTests: XCTestCase {
    private var words: DateWords {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return DateWords(calendar: calendar)
    }

    private func cedis(_ minor: Int64) -> MoneyDto { MoneyDto(minorUnits: minor, currency: "GHS") }
    private func share(_ bps: UInt16) -> ShareDto { ShareDto(basisPoints: bps, label: "\(bps / 100)%") }

    private func day(_ date: String, _ minor: Int64) -> DayDto { DayDto(date: date, spending: cedis(minor), levelBps: 0) }

    private func month(_ text: String, income: Int64, spending: Int64) -> TrendMonthDto {
        TrendMonthDto(month: text, startsOn: "\(text)-01", endsOn: "\(text)-30", income: cedis(income), spending: cedis(spending),
                      net: cedis(income - spending), incomeLevelBps: 0, spendingLevelBps: 0)
    }

    func testAMonthIsQuietOnlyWhenNothingMovedInAnyMonth() {
        let quiet = TrendDto(currency: "GHS", months: [month("2026-10", income: 0, spending: 0), month("2026-11", income: 0, spending: 0)], ticks: [])
        XCTAssertTrue(isQuiet(quiet))
        let moved = TrendDto(currency: "GHS", months: [month("2026-10", income: 0, spending: 0), month("2026-11", income: 0, spending: 500)], ticks: [])
        XCTAssertFalse(isQuiet(moved))
    }

    func testAPickedMonthSaysItsFiguresAndHowItIsSpoken() {
        let november = month("2026-11", income: 650_000, spending: 700_000)
        XCTAssertEqual(monthFigures(november, currency: "GHS", words: words),
                       "November 2026: 6,500.00 GHS in, 7,000.00 GHS out, −500.00 GHS difference.")
        XCTAssertEqual(monthSpoken(november, currency: "GHS", words: words),
                       "November 2026: money in 6,500.00 GHS, money out 7,000.00 GHS")
    }

    func testTheBiggestDayIsTheFirstOfEqualsAndAMonthWithNoSpendingHasNoSummary() {
        let daily = DailyDto(currency: "GHS", startsOn: "2026-11-01", endsOn: "2026-11-30", total: cedis(12_000),
                             days: [day("2026-11-01", 0), day("2026-11-03", 5_000), day("2026-11-05", 2_000), day("2026-11-09", 5_000)], ticks: [])
        XCTAssertEqual(biggestDay(daily)?.date, "2026-11-03")
        XCTAssertEqual(dailySummary(daily, words: words), "120.00 GHS in all, on 3 days. The most was 50.00 on Tuesday 3 November.")

        let still = DailyDto(currency: "GHS", startsOn: "2026-11-01", endsOn: "2026-11-30", total: cedis(0), days: [day("2026-11-01", 0)], ticks: [])
        XCTAssertNil(dailySummary(still, words: words))
        let one = DailyDto(currency: "GHS", startsOn: "2026-11-01", endsOn: "2026-11-30", total: cedis(900), days: [day("2026-11-02", 900)], ticks: [])
        XCTAssertEqual(dailySummary(one, words: words), "9.00 GHS in all, on 1 day. The most was 9.00 on Monday 2 November.")
    }

    func testASplitListsEachCategoryThenItsPartsWithTheParentsOwnShareLast() {
        let food = LineDto(categoryId: "food", name: "Food", total: cedis(10_000), share: share(8_000), own: cedis(2_000), ownShare: share(1_600),
                           children: [PartDto(categoryId: "market", name: "Market", total: cedis(8_000), share: share(6_400))])
        let none = LineDto(categoryId: nil, name: nil, total: cedis(2_500), share: share(2_000), own: cedis(2_500), ownShare: share(2_000), children: [])
        let lines = shareLines(SideDto(total: cedis(12_500), lines: [food, none]))
        XCTAssertEqual(lines.map(\.name), ["Food", "Market", "Food, other", "No category"])
        XCTAssertEqual(lines.map(\.isPart), [false, true, true, false])
        XCTAssertEqual(lines.last?.isUnnamed, true)
        XCTAssertEqual(Set(lines.map(\.id)).count, lines.count, "every row has its own id")
    }
}
