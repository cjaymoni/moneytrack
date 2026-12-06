import XCTest
@testable import MoneytrackKit

/// The iPhone design's ledger, budgets and outlook wording and arithmetic.
final class BoardTests: XCTestCase {
    private var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    private var words: DateWords { DateWords(calendar: utc) }
    private let sync = SyncMetaDto(createdAt: "2026-11-01T00:00:00Z", updatedAt: "2026-11-01T00:00:00Z", deletedAt: nil, deviceId: "d")
    /// Thursday 10 November 2026, noon UTC.
    private let now = ISO8601DateFormatter().date(from: "2026-11-10T12:00:00Z")!

    private func cedis(_ minor: Int64, _ currency: String = "GHS") -> MoneyDto { MoneyDto(minorUnits: minor, currency: currency) }

    private func account(_ id: String, _ name: String, currency: String = "GHS") -> AccountDto {
        AccountDto(id: id, name: name, kind: .momo, currency: currency, openingBalance: cedis(0, currency), archivedAt: nil, sortOrder: 0, sync: sync)
    }

    private func tx(_ id: String, _ accountId: String, _ at: String, _ direction: Direction, _ minor: Int64,
                    status: TxStatus = .confirmed, source: TxSource = .manual, transferId: String? = nil,
                    recurringId: String? = nil, categoryId: String? = nil, currency: String = "GHS") -> TransactionDto {
        TransactionDto(id: id, accountId: accountId, direction: direction, amount: cedis(minor, currency), bookedAt: at,
                       categoryId: categoryId, label: "Row \(id)", counterparty: nil, note: nil, status: status, source: source,
                       sourceRef: nil, externalId: nil, recurringId: recurringId, transferId: transferId, counted: nil, sync: sync)
    }

    private func rule(_ id: String, _ freq: RecurrenceFreq, interval: UInt16 = 1) -> RecurringRuleDto {
        RecurringRuleDto(id: id, name: "Rent", accountId: "momo", direction: .out, amount: cedis(140_000), categoryId: nil,
                         label: "Rent", counterparty: nil, freq: freq, interval: interval, byMonthDay: nil, byWeekday: nil,
                         startsOn: "2026-11-25", endsOn: nil, generatedThrough: nil, timezone: "UTC", sync: sync)
    }

    // MARK: Figures

    func testAFigureSplitsIntoSignWholeAndPesewas() {
        XCTAssertEqual(figureParts("2,418.60"), FigureParts(isNegative: false, whole: "2,418", decimals: ".60"))
        XCTAssertEqual(figureParts("−13.50"), FigureParts(isNegative: true, whole: "13", decimals: ".50"))
        XCTAssertEqual(figureParts("864"), FigureParts(isNegative: false, whole: "864", decimals: ""))
        XCTAssertEqual(figureParts(""), FigureParts(isNegative: false, whole: "", decimals: ""))
    }

    func testWholeUnitsRoundHalfAwayFromZero() {
        XCTAssertEqual(wholeText(cedis(43_149)), "431")
        XCTAssertEqual(wholeText(cedis(43_150)), "432")
        XCTAssertEqual(wholeText(cedis(-4_650)), "−47")
        XCTAssertEqual(wholeText(cedis(205_000)), "2,050")
        XCTAssertEqual(wholeText(cedis(-40)), "0")
        XCTAssertEqual(wholeText(cedis(0)), "0")
    }

    func testCedisWearTheCediSign() {
        XCTAssertEqual(currencyMark("GHS"), "GH₵")
        XCTAssertEqual(currencyMark("USD"), "USD")
    }

    // MARK: The ledger

    private var inputs: [BoardInput] {
        [
            BoardInput(account: account("momo", "MTN MoMo"), rows: [
                tx("a", "momo", "2026-11-10T09:00:00Z", .out, 18_420, source: .sms),
                tx("b", "momo", "2026-11-08T09:00:00Z", .out, 6_250),
                tx("m1", "momo", "2026-11-01T09:00:00Z", .out, 50_000, transferId: "t"),
                tx("p", "momo", "2026-11-25T09:00:00Z", .out, 140_000, status: .pending, recurringId: "r"),
                tx("far", "momo", "2027-02-25T09:00:00Z", .out, 140_000, status: .pending),
            ], balance: cedis(116_420)),
            BoardInput(account: account("gcb", "GCB Bank"), rows: [
                tx("m2", "gcb", "2026-11-01T09:00:00Z", .in, 50_000, transferId: "t"),
                tx("c", "gcb", "2026-11-10T08:00:00Z", .out, 500),
            ], balance: cedis(94_200)),
        ]
    }

    func testAllAccountsAddsUpOneCurrencyAndListsEachAccount() {
        let board = board(scope: .all, inputs: inputs, categories: [], rules: [], now: now, words: words)
        XCTAssertEqual(board.header.balance, "2,106.20")
        XCTAssertEqual(board.header.date, "Tuesday 10 November")
        XCTAssertEqual(board.header.serial.map(\.name), ["MTN MoMo", "GCB Bank"])
    }

    func testOneAccountShowsOnlyItsOwnBalanceAndNoStrip() {
        let board = board(scope: .account("gcb"), inputs: inputs, categories: [], rules: [], now: now, words: words)
        XCTAssertEqual(board.header.balance, "942.00")
        XCTAssertEqual(board.header.serial, [])
        XCTAssertEqual(board.days.flatMap(\.rows).map(\.id), ["c", "m2"])
    }

    func testDaysRunNewestFirstWithTheirTotals() {
        let board = board(scope: .all, inputs: inputs, categories: [], rules: [], now: now, words: words)
        XCTAssertEqual(board.days.map(\.title), ["Today", "Sunday 8 Nov", "Sunday 1 Nov"])
        XCTAssertEqual(board.days.map(\.total), ["−189.20", "−62.50", "not counted"])
        XCTAssertEqual(board.days[0].rows.map(\.id), ["a", "c"])
    }

    func testAMoveShowsOnceAcrossAccountsAndAsALegWithinOne() {
        let all = board(scope: .all, inputs: inputs, categories: [], rules: [], now: now, words: words)
        let move = all.days[2].rows
        XCTAssertEqual(move.map(\.id), ["m1"])
        XCTAssertEqual(move[0].sub, "Transfer between your accounts")
        XCTAssertEqual(move[0].amount, "500.00")
        XCTAssertFalse(move[0].isIncome)
        let one = board(scope: .account("gcb"), inputs: inputs, categories: [], rules: [], now: now, words: words)
        XCTAssertEqual(one.days.last?.rows.first?.amount, "+500.00")
        XCTAssertEqual(move[0].transferId, "t")
        XCTAssertEqual(one.days.last?.rows.first?.transferId, "t", "each side knows the move it belongs to")
    }

    func testADueRowSaysWhatMarkingItDoes() {
        let rows = [
            tx("pm", "momo", "2026-11-09T09:00:00Z", .out, 20_000, status: .pending, transferId: "t2"),
            tx("pin", "momo", "2026-11-09T10:00:00Z", .in, 30_000, status: .pending),
            tx("pout", "momo", "2026-11-09T11:00:00Z", .out, 5_000, status: .pending),
        ]
        let shown = board(scope: .account("momo"), inputs: [BoardInput(account: account("momo", "MTN MoMo"), rows: rows, balance: cedis(0))],
                          categories: [], rules: [], now: now, words: words)
        let labels = Dictionary(uniqueKeysWithValues: shown.days.flatMap(\.rows).map { ($0.id, $0.settleLabel) })
        XCTAssertEqual(labels, ["pm": "Mark as moved", "pin": "Mark as received", "pout": "Mark as paid"])
        XCTAssertTrue(shown.days.flatMap(\.rows).allSatisfy(\.isDue))
    }

    func testRowsSayAccountCategoryAndHowTheyGotHere() {
        let board = board(scope: .all, inputs: inputs, categories: [], rules: [rule("r", .monthly)], now: now, words: words)
        let checked = board.days[0].rows[0]
        XCTAssertEqual(checked.sub, "MTN MoMo · No category")
        XCTAssertEqual(checked.proof, .checked)
        XCTAssertEqual(checked.thread, .checked)
        XCTAssertEqual(board.days[1].rows[0].thread, .byHand)
        XCTAssertEqual(board.checkedIds, ["a"])
    }

    func testPlannedRowsSayHowOftenAndWhenAndFarOnesAreCounted() {
        let board = board(scope: .all, inputs: inputs, categories: [], rules: [rule("r", .monthly)], now: now, words: words)
        XCTAssertEqual(board.planned.map(\.sub), ["MTN MoMo · every month · 25 Nov"])
        XCTAssertNil(board.planned[0].proof)
        XCTAssertEqual(board.planned[0].thread, .planned)
        XCTAssertEqual(board.beyond, 1)
    }

    func testRepeatsAreSpokenInPlainWords() {
        XCTAssertEqual(recurrenceWords(.monthly, interval: 1), "every month")
        XCTAssertEqual(recurrenceWords(.weekly, interval: 2), "every 2 weeks")
        XCTAssertEqual(recurrenceWords(.daily, interval: 0), "every day")
    }

    func testADayInTwoCurrenciesLeavesItsTotalBlank() {
        XCTAssertEqual(dayTotal([tx("x", "a", "2026-11-10T09:00:00Z", .out, 100),
                                 tx("y", "b", "2026-11-10T09:00:00Z", .out, 100, currency: "USD")]), "")
        XCTAssertEqual(dayTotal([tx("z", "a", "2026-11-10T09:00:00Z", .in, 420_000)]), "+4,200.00")
    }

    func testAnEmptyLedgerIsEmpty() {
        let board = board(scope: .all, inputs: [], categories: [], rules: [], now: now, words: words)
        XCTAssertTrue(board.isEmpty)
        XCTAssertEqual(board.header.balance, "0.00")
    }

    // MARK: Waiting

    private func line(_ source: InboxSource, at: String) -> InboxLineDto {
        InboxLineDto(id: "l", source: source, fileName: nil, lineNo: nil,
                     candidate: CandidateDto(accountId: "momo", direction: .out, amount: cedis(15_000), bookedAt: at, label: "Kwame Fuel",
                                             counterparty: nil, categoryId: nil, categoryConfidenceBps: 0, externalId: nil, reportedBalance: nil),
                     suspects: [], twins: [])
    }

    func testALineThatMayBeInTheLedgerSaysHowSureAndOffersToAddAnyway() {
        var waiting = line(.csv, at: "2026-11-10T00:00:00Z")
        XCTAssertEqual(addLineTitle(waiting), "Add to ledger")
        let row = tx("t1", "momo", "2026-11-10T08:00:00Z", .out, 15_000)
        waiting.suspects = [InboxSuspectDto(transaction: row, scoreBps: 9_000, certain: false, signals: [.sameAmount])]
        XCTAssertEqual(addLineTitle(waiting), "Add anyway")
        XCTAssertEqual(suspectHeading(waiting.suspects[0]), "Might already be in the ledger")
        let sure = InboxSuspectDto(transaction: row, scoreBps: 10_000, certain: true, signals: [.sameExternalId])
        XCTAssertEqual(suspectHeading(sure), "Already in the ledger, with the same bank reference")
    }

    func testTwinsSayWhereTheOtherCopyCameFrom() {
        var waiting = line(.csv, at: "2026-11-10T00:00:00Z")
        waiting.twins = [
            InboxTwinDto(id: "a", fileName: "nov.csv", lineNo: 4, label: "Kwame Fuel"),
            InboxTwinDto(id: "b", fileName: "nov.ofx", lineNo: nil, label: "KWAME FUEL"),
            InboxTwinDto(id: "c", fileName: nil, lineNo: nil, label: "Fuel"),
        ]
        XCTAssertEqual(twinLines(waiting), [
            "Also in nov.csv, line 4: Kwame Fuel",
            "Also in nov.ofx: KWAME FUEL",
            "Also in another file: Fuel",
        ])
    }

    func testTheWaitingHeadCountsAlertsAndNamesWhereTheyCameFrom() {
        XCTAssertEqual(waitingTitle(1), "1 alert waiting for you")
        XCTAssertEqual(waitingTitle(2), "2 alerts waiting for you")
        XCTAssertEqual(waitingSource([line(.csv, at: "2026-11-10T00:00:00Z")]), "from your statement import")
        XCTAssertEqual(waitingSource([line(.sms, at: "2026-11-10T00:00:00Z")]), "from your texts")
        XCTAssertEqual(waitingSource([line(.sms, at: "2026-11-10T00:00:00Z"), line(.csv, at: "2026-11-10T00:00:00Z")]), "from your imports")
    }

    func testAnAlertFromTodayShowsItsTimeAndAStatementLineItsDay() {
        XCTAssertEqual(waitingSub(line(.sms, at: "2026-11-10T09:38:00Z"), accountName: "MTN MoMo", now: now, words: words),
                       "MTN MoMo · 09:38 · not counted yet")
        XCTAssertEqual(waitingSub(line(.csv, at: "2026-11-10T00:00:00Z"), accountName: nil, now: now, words: words),
                       "10 Nov · not counted yet")
    }

    // MARK: Budgets

    private func view(_ id: String, _ name: String, spent: Int64, cap: Int64, bps: UInt16, _ level: BudgetLevel) -> BudgetViewDto {
        let status = BudgetStatusDto(budgetId: id, periodStartsOn: "2026-11-01", periodEndsOn: "2026-11-30", cap: cedis(cap),
                                     spent: cedis(spent), remaining: cedis(cap - spent), usedBps: bps, level: level)
        let budget = BudgetDto(id: id, categoryId: nil, period: .monthly, cap: cedis(cap), startsOn: "2026-11-01", endsOn: nil, warnAtBps: 8_000, sync: sync)
        return BudgetViewDto(budget: budget, name: name, now: status, expected: nil)
    }

    private var views: [BudgetViewDto] {
        [
            view("g", "Groceries", spent: 43_100, cap: 50_000, bps: 8_620, .warning),
            view("t", "Transport", spent: 24_600, cap: 20_000, bps: 12_300, .over),
            view("u", "Utilities", spent: 5_000, cap: 35_000, bps: 1_428, .under),
        ]
    }

    func testTheSummaryAddsUpWhatIsLeftThisPeriod() {
        let summary = budgetsSummary(views, today: now, words: words)
        XCTAssertEqual(summary?.left, "323")
        XCTAssertEqual(summary?.cap, "1,050")
        XCTAssertEqual(summary?.meta, "727 spent · 21 days to go · 1 over its cap")
        XCTAssertEqual(summary?.period, "November · GH₵")
        XCTAssertNil(budgetsSummary([], today: now, words: words))
    }

    func testBudgetsListWorstFirstAndSayHowTheyStand() {
        let cards = budgetCards(views, today: now, calendar: utc)
        XCTAssertEqual(cards.map(\.name), ["Transport", "Groceries", "Utilities"])
        XCTAssertEqual(cards.map(\.left), ["46", "69", "300"])
        XCTAssertEqual(cards.map(\.footLeft), ["246 of 200", "431 of 500", "50 of 350"])
        XCTAssertEqual(cards.map(\.footRight), ["123%", "Tight", "Under pace"])
        XCTAssertTrue(cards[0].isOver)
    }

    func testSpendingAheadOfAnEvenPaceRunsAhead() {
        let early = view("e", "Eating out", spent: 20_000, cap: 40_000, bps: 5_000, .under)
        XCTAssertEqual(budgetCards([early], today: now, calendar: utc).first?.footRight, "Running ahead")
    }

    // MARK: Outlook

    private func outlook(_ account: AccountDto, start: Int64, points: [TransactionDto]) -> OutlookDto {
        OutlookDto(account: account, confirmed: cedis(start), projected: cedis(start), from: "2026-11-10T12:00:00Z",
                   until: "2026-12-10T12:00:00Z", start: cedis(start), startLevelBps: 0,
                   points: points.map { OutlookPointDto(transaction: $0, balanceAfter: cedis(0), levelBps: 0) },
                   low: cedis(0), lowTransactionId: nil, high: cedis(0), zeroLevelBps: 0, shortfall: .none, shortfallTransactionId: nil)
    }

    func testTheWalkAddsAccountsTogetherAndFindsTheLowestDay() throws {
        let walk = try XCTUnwrap(outlookWalk([
            outlook(account("momo", "MoMo"), start: 100_000, points: [tx("rent", "momo", "2026-11-25T09:00:00Z", .out, 140_000, status: .pending)]),
            outlook(account("gcb", "GCB"), start: 20_000, points: [tx("pay", "gcb", "2026-11-28T09:00:00Z", .in, 420_000, status: .pending)]),
        ]))
        XCTAssertEqual(walk.start, 120_000)
        XCTAssertEqual(walk.steps.map(\.balance), [-20_000, 400_000])
        XCTAssertEqual(walk.low.balance, -20_000)
        XCTAssertEqual(lowSentence(walk, words: words), LowSentence(lead: "You go below zero. Lowest on ", bold: "25 Nov", tail: ", after Row rent."))
    }

    func testWhenNothingPlannedGoesLowerTodayIsTheLowest() throws {
        let walk = try XCTUnwrap(outlookWalk([outlook(account("momo", "MoMo"), start: 5_000, points: [])]))
        XCTAssertNil(walk.low.step)
        XCTAssertEqual(lowSentence(walk, words: words).lead, "You stay above zero. Today is the lowest point.")
        XCTAssertNil(outlookWalk([]))
    }

    func testTheScaleKeepsRoomBelowZero() throws {
        let walk = try XCTUnwrap(outlookWalk([outlook(account("momo", "MoMo"), start: 100_000, points: [])]))
        let scale = WalkScale(walk)
        XCTAssertEqual(scale.bottom, -16_000)
        XCTAssertEqual(scale.depth(100_000), 0)
        XCTAssertEqual(scale.depth(-16_000), 1)
    }

    func testTheRangeLabelNamesItsLastDay() {
        XCTAssertEqual(outlookRangeLabel(days: 30, from: now, words: words), "To 10 Dec")
    }
}
