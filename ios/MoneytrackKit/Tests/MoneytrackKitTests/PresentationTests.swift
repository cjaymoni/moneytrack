import XCTest
@testable import MoneytrackKit

/// The screens' wording and arrangement, which must match Android's string for string.
final class PresentationTests: XCTestCase {
    private var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    func testAmountsAreGroupedInThreesWithTheTrueMinus() {
        XCTAssertEqual(grouped("-12500.00"), "−12,500.00")
        XCTAssertEqual(grouped("1234567"), "1,234,567")
        XCTAssertEqual(grouped("999.50"), "999.50")
        XCTAssertEqual(grouped("0.00"), "0.00")
    }

    func testTextThatIsNotAnAmountComesBackUntouched() {
        XCTAssertEqual(grouped("—"), "—")
        XCTAssertEqual(grouped("12.5x"), "12.5x")
        XCTAssertEqual(grouped(""), "")
    }

    func testTheWeaveGrowsInSevenWholeSteps() {
        XCTAssertEqual(wovenFraction(0.1), 0)
        XCTAssertEqual(wovenFraction(0.15), 1.0 / 7, accuracy: 0.0001)
        XCTAssertEqual(wovenFraction(0.99), 6.0 / 7, accuracy: 0.0001)
        XCTAssertEqual(wovenFraction(1), 1)
        XCTAssertEqual(wovenFraction(-1), 0)
    }

    func testTheMeterPutsTheLimitFourFifthsAlong() {
        XCTAssertEqual(meter(usedBps: 8_500).spent, 0.68, accuracy: 0.0001)
        XCTAssertEqual(meter(usedBps: 12_500), Meter(spent: 0.8, past: 0.2))
        XCTAssertEqual(meter(usedBps: 65_535), Meter(spent: 0.8, past: 0.2))
        XCTAssertEqual(meter(usedBps: 0), Meter(spent: 0, past: 0))
    }

    func testEvenPaceCountsTodayAndReachesTheLimitOnTheLastDay() {
        let day5 = utc.date(from: DateComponents(year: 2026, month: 12, day: 5))!
        let day10 = utc.date(from: DateComponents(year: 2026, month: 12, day: 10))!
        XCTAssertEqual(paceAt(startsOn: "2026-12-01", endsOn: "2026-12-10", today: day5, calendar: utc), 0.4, accuracy: 0.0001)
        XCTAssertEqual(paceAt(startsOn: "2026-12-01", endsOn: "2026-12-10", today: day10, calendar: utc), capAt, accuracy: 0.0001)
    }

    func testASealTakesTheFirstLetterCapitalised() {
        XCTAssertEqual(sealInitial("groceries"), "G")
        XCTAssertEqual(sealInitial("  ɔdɔ"), "Ɔ")
        XCTAssertEqual(sealInitial(" "), "·")
    }

    func testDatesReadInBritishEnglishOnTheReadersClock() {
        let words = DateWords(calendar: utc)
        let date = utc.date(from: DateComponents(year: 2026, month: 11, day: 10, hour: 12))!
        XCTAssertEqual(words.gutter(date), "10 NOV")
        XCTAssertEqual(words.long(date), "Tuesday 10 November 2026")
        XCTAssertEqual(words.dayMonth(date), "10 November")
    }
}
