import XCTest
@testable import MoneytrackKit

/// Choosing a report and laying out its PDF: Android's ReportChoiceTest and ReportLayoutTest.
final class ReportTests: XCTestCase {
    private var words: DateWords {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return DateWords(calendar: calendar)
    }

    private func day(_ text: String) -> Date { ISO8601DateFormatter().date(from: "\(text)T12:00:00Z")! }

    /// Every character half its size wide: crude, but the layout only needs widths to agree.
    private let width: (String, ReportTextStyle) -> Double = { text, style in Double(text.count) * style.size * 0.5 }

    private var november: ReportPeriod { ReportChoice(today: day("2026-11-15")).period(words) }
    private var madeOn: Date { day("2026-12-05") }

    private func ghs(_ minor: Int64, _ currency: String = "GHS") -> MoneyDto { MoneyDto(minorUnits: minor, currency: currency) }
    private let nothing = ShareDto(basisPoints: 0, label: "0%")

    private func side(_ total: Int64, _ lines: LineDto...) -> SideDto { SideDto(total: ghs(total), lines: lines) }

    private func line(_ name: String?, _ total: Int64, _ share: String, children: [PartDto] = [], own: Int64? = nil) -> LineDto {
        LineDto(categoryId: name.map { "id-\($0)" }, name: name, total: ghs(total), share: ShareDto(basisPoints: 0, label: share),
                own: ghs(own ?? total), ownShare: nothing, children: children)
    }

    private func breakdown(_ spending: SideDto, _ income: SideDto, net: Int64, currency: String = "GHS") -> BreakdownDto {
        BreakdownDto(currency: currency, startsOn: "2026-11-01", endsOn: "2026-11-30", spending: spending, income: income, net: ghs(net, currency))
    }

    private func row(_ label: String, _ minor: Int64, day: Int = 3, direction: Direction = .out, account: String = "Wallet",
                     category: String? = "Transport", counterparty: String? = nil, note: String? = nil, isTransfer: Bool = false) -> ReportRowDto {
        ReportRowDto(date: String(format: "2026-11-%02d", day), account: account, label: label, counterparty: counterparty, category: category,
                     direction: direction, amount: ghs(minor), isTransfer: isTransfer, note: note)
    }

    private func report(_ sections: ReportSectionDto...) -> ReportDto { ReportDto(startsOn: "2026-11-01", endsOn: "2026-11-30", sections: sections) }

    private struct Placed {
        let text: String
        let x: Double
        let baseline: Double
        let style: ReportTextStyle
        let isMuted: Bool
    }

    private func texts(_ page: [ReportItem]) -> [Placed] {
        page.compactMap { item in
            guard case let .text(text, x, baseline, style, _, isMuted) = item else { return nil }
            return Placed(text: text, x: x, baseline: baseline, style: style, isMuted: isMuted)
        }
    }

    private func allTexts(_ pages: [[ReportItem]]) -> [String] { pages.flatMap(texts).map(\.text) }

    private func oneMonth(_ rows: [ReportRowDto]) -> ReportSectionDto {
        ReportSectionDto(breakdown: breakdown(side(7_500, line("Transport", 7_500, "100%")), side(400_000, line(nil, 400_000, "100%")), net: 392_500),
                         rows: rows)
    }

    private func layOut(_ report: ReportDto) -> [[ReportItem]] {
        layOutReport(report, period: november, madeOn: madeOn, words: words, width: width)
    }

    // MARK: Choosing

    func testAMonthCoversItsFirstToLastDayALeapFebruaryIncluded() {
        let february = ReportChoice(today: day("2028-02-10")).period(words)
        XCTAssertEqual(words.isoDay(february.firstDay), "2028-02-01")
        XCTAssertEqual(words.isoDay(february.lastDay), "2028-02-29")
        XCTAssertEqual(february.title, "February 2028")
        XCTAssertEqual(ReportChoice(today: day("2028-02-10")).fileName(words), "moneytrack-report-2028-02.pdf")
    }

    func testAYearCoversJanuaryToDecember() {
        let year = ReportChoice(today: day("2026-06-10"), span: .year, format: .csv)
        XCTAssertEqual(words.isoDay(year.period(words).firstDay), "2026-01-01")
        XCTAssertEqual(words.isoDay(year.period(words).lastDay), "2026-12-31")
        XCTAssertEqual(year.fileName(words), "moneytrack-report-2026.csv")
    }

    func testLaterStopsAtThisMonthAndAYearStepKeepsTheMonthNoLaterThanToday() {
        let today = day("2026-12-06")
        let calendar = words.calendar
        let december = ReportChoice(today: today)
        XCTAssertFalse(december.canGoLater(today: today, calendar: calendar))
        XCTAssertEqual(december.later(today: today, calendar: calendar), december)

        var lastYear = ReportChoice(today: day("2025-12-20"), span: .year)
        XCTAssertTrue(lastYear.canGoLater(today: today, calendar: calendar))
        lastYear = lastYear.later(today: today, calendar: calendar)
        XCTAssertEqual(lastYear.month, today, "never past today")
    }

    func testEarlierStopsAtTheEarliestYear() {
        let calendar = words.calendar
        let first = ReportChoice(today: day("2000-01-15"))
        XCTAssertFalse(first.canGoEarlier(calendar))
        XCTAssertEqual(first.earlier(calendar), first)
        XCTAssertTrue(ReportChoice(today: day("2000-02-15")).canGoEarlier(calendar))
        XCTAssertFalse(ReportChoice(today: day("2000-06-15"), span: .year).canGoEarlier(calendar))
    }

    // MARK: Laying out

    func testAPeriodWithNothingInItIsOnePageThatSaysSo() {
        let pages = layOut(report())
        XCTAssertEqual(pages.count, 1)
        let all = allTexts(pages)
        XCTAssertEqual(all.first, "Moneytrack report")
        XCTAssertTrue(all.contains("November 2026"))
        XCTAssertTrue(all.contains("1 November 2026 to 30 November 2026 · Made on 5 December 2026"))
        XCTAssertTrue(all.contains(nothingRecorded))
        XCTAssertTrue(all.contains("Page 1 of 1"))
    }

    func testAMonthListsItsTotalsCategoriesAndEveryRowInOrder() {
        let all = allTexts(layOut(report(oneMonth([
            row("Salary", 400_000, day: 1, direction: .in, category: nil),
            row("Trotro", 7_500, day: 3, counterparty: "Kaneshie"),
        ]))))
        XCTAssertTrue(all.contains("Summary"))
        XCTAssertEqual(Array(all.drop { $0 != "Money in" }.prefix(2)), ["Money in", "4,000.00"])
        XCTAssertEqual(Array(all.drop { $0 != "Net" }.prefix(2)), ["Net", "3,925.00"])
        XCTAssertTrue(all.contains("No category"))
        let table = Array(all.drop { $0 != "Amount" }.dropFirst())
        XCTAssertEqual(Array(table.prefix(5)), ["1 Nov", "Salary", "", "Wallet", "+4,000.00"])
        XCTAssertEqual(Array(table.dropFirst(5).prefix(5)), ["3 Nov", "Trotro · Kaneshie", "Transport", "Wallet", "−75.00"])
        XCTAssertFalse(all.contains(transfersNote))
    }

    func testATransferIsMarkedAndExplainedAndASectionOfOnlyTransfersSaysSo() {
        let all = allTexts(layOut(report(oneMonth([row("To savings", 50_000, category: nil, isTransfer: true)]))))
        XCTAssertEqual(Array(all.drop { $0 != "To savings" }.prefix(2)), ["To savings", "Transfer"])
        XCTAssertTrue(all.contains(transfersNote))

        let onlyMoves = ReportSectionDto(breakdown: breakdown(side(0), side(0), net: 0), rows: [row("To savings", 50_000, category: nil, isTransfer: true)])
        let moves = allTexts(layOut(report(onlyMoves)))
        XCTAssertTrue(moves.contains(onlyTransfers))
        XCTAssertFalse(moves.contains("Spending by category"))
    }

    func testAChildIsListedUnderItsParentWithTheParentsOwnShare() {
        let food = line("Food", 10_000, "100%", children: [PartDto(categoryId: "id-lunch", name: "Lunch", total: ghs(6_000),
                                                                    share: ShareDto(basisPoints: 0, label: "60%"))], own: 4_000)
        let section = ReportSectionDto(breakdown: breakdown(side(10_000, food), side(0), net: -10_000), rows: [row("Waakye", 10_000)])
        XCTAssertEqual(Array(allTexts(layOut(report(section))).drop { $0 != "Food" }.prefix(7)),
                       ["Food", "100%", "100.00", "Lunch", "60%", "60.00", "Food, other"])
    }

    func testTwoCurrenciesGetASectionEach() {
        var domain = row("Domain", 1_000)
        domain.amount = ghs(1_000, "USD")
        let dollars = ReportSectionDto(breakdown: breakdown(side(1_000), side(0), net: -1_000, currency: "USD"), rows: [domain])
        let all = allTexts(layOut(report(oneMonth([row("Trotro", 7_500)]), dollars)))
        XCTAssertTrue(all.contains("In GHS"))
        XCTAssertTrue(all.contains("In USD"))
        XCTAssertFalse(all.contains("Summary"))
    }

    func testALongMonthRunsOntoNumberedHeadedPagesNonePastTheFooter() {
        let rows = (1...200).map { row("Fare \($0)", Int64(100 * $0), day: 1 + $0 % 28, note: $0 % 3 == 0 ? "Paid in coins" : nil) }
        let pages = layOut(report(oneMonth(rows)))
        XCTAssertGreaterThanOrEqual(pages.count, 3)
        let footerTop = reportPageHeight - reportPageMargin - 24
        for (index, page) in pages.enumerated() {
            let placed = texts(page)
            XCTAssertTrue(placed.contains { $0.text == "Page \(index + 1) of \(pages.count)" })
            for text in placed where !text.text.hasPrefix("Page ") && !text.text.hasPrefix("Moneytrack · ") {
                XCTAssertLessThanOrEqual(text.baseline, footerTop, "“\(text.text)” on page \(index + 1) sits in the footer")
            }
            if index > 0 { XCTAssertTrue(placed.contains { $0.text == "Description" }, "page \(index + 1) has no table headings") }
        }
        XCTAssertEqual(allTexts(pages).filter { $0.hasPrefix("Fare ") }, rows.map(\.label))
    }

    func testALongDescriptionIsCutAndAnAmountNeverIs() {
        let longLabel = String(repeating: "Payment to a merchant whose name goes on and on and on well past any column", count: 2)
        let placed = texts(layOut(report(oneMonth([row(longLabel, 922_337_203_685_477_580, account: "My very long savings account name")])))[0])
        XCTAssertTrue(placed.first { $0.text.hasPrefix("Payment to") }!.text.hasSuffix("…"))
        let amount = placed.first { $0.text.hasPrefix("−") }!
        XCTAssertEqual(amount.text, "−9,223,372,036,854,775.80")
        XCTAssertGreaterThan(width(amount.text, amount.style), 78)
        let account = placed.first { $0.text.hasPrefix("My very") }!
        XCTAssertTrue(account.text.hasSuffix("…"))
        XCTAssertLessThanOrEqual(account.x + width(account.text, account.style), amount.x - width(amount.text, amount.style))
    }

    func testANoteGoesUnderItsRowsDescription() {
        let placed = texts(layOut(report(oneMonth([row("Trotro", 500, note: "Paid for two")])))[0])
        let label = placed.first { $0.text == "Trotro" }!
        let note = placed.first { $0.text == "Paid for two" }!
        XCTAssertEqual(label.x, note.x)
        XCTAssertGreaterThan(note.baseline, label.baseline)
        XCTAssertTrue(note.isMuted)
    }

    func testFittingKeepsWhatFitsFlattensBreaksAndNeverSplitsACharacter() {
        XCTAssertEqual(fitted("Kenkey", style: .body, space: 100, width: width), "Kenkey")
        XCTAssertEqual(fitted("two\n  lines", style: .body, space: 100, width: width), "two lines")
        XCTAssertEqual(fitted("abcdefghijklmnop", style: .body, space: 45, width: width), "abcdefghi…")
        XCTAssertEqual(fitted(String(repeating: "🇬🇭", count: 12), style: .body, space: 45, width: width), String(repeating: "🇬🇭", count: 9) + "…")
    }
}
