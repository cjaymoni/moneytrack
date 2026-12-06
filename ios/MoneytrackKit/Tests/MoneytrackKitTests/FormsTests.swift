import XCTest
@testable import MoneytrackKit

/// The budget, repeating, category and import forms: what they check and what they say.
final class FormsTests: XCTestCase {
    private var words: DateWords {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return DateWords(calendar: calendar)
    }

    private func day(_ text: String) -> Date { ISO8601DateFormatter().date(from: "\(text)T12:00:00Z")! }

    // MARK: Amounts

    func testAnAmountIsReadInRustAndMustBeAboveZero() {
        XCTAssertEqual(positiveAmount(" 12.5 ", currency: "GHS"), .read(1_250))
        XCTAssertEqual(positiveAmount("0", currency: "GHS"), .refused("Enter an amount above zero."))
        XCTAssertEqual(positiveAmount("1.234", currency: "GHS"), .refused("That has more decimal places than GHS uses."))
        XCTAssertEqual(positiveAmount("abc", currency: "GHS"), .refused("Enter the amount as digits, like 12.50 — no commas."))
    }

    func testACountMayBeBelowZeroButAnEntryMayNot() {
        XCTAssertEqual(anyAmount("-40.00", currency: "GHS"), .read(-4_000))
        XCTAssertEqual(anyAmount("0", currency: "GHS"), .read(0))
        XCTAssertEqual(positiveAmount("-40.00", currency: "GHS"), .refused("Enter an amount above zero."))
        XCTAssertEqual(anyAmount("1,200", currency: "GHS"), .refused("Enter the amount as digits, like 12.50 — no commas."))
    }

    func testACountSaysWhetherItAgreedOrWhatItAdded() {
        let sync = SyncMetaDto(createdAt: "2026-12-01T00:00:00Z", updatedAt: "2026-12-01T00:00:00Z", deletedAt: nil, deviceId: "d")
        let cedis = { (minor: Int64) in MoneyDto(minorUnits: minor, currency: "GHS") }
        let agreed = CountResult(ReconciledDto(ledger: cedis(95_000), counted: cedis(95_000), adjustment: nil))
        XCTAssertEqual(agreed.sentence, "Already right: the balance here is also 950.00 GHS.")

        let adjustment = TransactionDto(id: "adj", accountId: "momo", direction: .out, amount: cedis(5_000), bookedAt: "2026-12-06T09:00:00Z",
                                        categoryId: nil, label: "Balance adjustment", counterparty: nil, note: nil, status: .confirmed,
                                        source: .adjustment, sourceRef: nil, externalId: nil, recurringId: nil, transferId: nil,
                                        counted: cedis(90_000), sync: sync)
        let adjusted = CountResult(ReconciledDto(ledger: cedis(95_000), counted: cedis(90_000), adjustment: adjustment))
        XCTAssertEqual(adjusted, .adjusted(ledger: cedis(95_000), counted: cedis(90_000), signed: signedText(cedis(5_000), .out), adjustmentId: "adj"))
        XCTAssertEqual(adjusted.sentence, "The balance here was 950.00; you entered 900.00. Added an adjustment of \(signedText(cedis(5_000), .out)).")
        XCTAssertEqual(CountResult.undone.sentence, "Undone. The balance is back to what it was.")
    }

    func testARefusalSaysTheStoresReasonAndAnythingElseTheFallback() {
        let refused = StoreError.Invalid(entity: "budget", reason: "a budget for this category already runs this period")
        XCTAssertEqual(refusalOr(refused, "Try again."), "A budget for this category already runs this period.")
        XCTAssertEqual(refusalOr(StoreError.Closed, "Try again."), "Try again.")
    }

    // MARK: Budgets and repeating

    func testWarningsReadAsPercentagesOrNever() {
        XCTAssertEqual(warnChoices.map(warnLabel), ["Never", "At 50%", "At 70%", "At 80%", "At 90%"])
        XCTAssertEqual(periodWord(.monthly), "a month")
    }

    func testCadenceSaysHowASeriesRepeats() {
        XCTAssertEqual(cadence(.monthly, interval: 1, startsOn: day("2026-12-01"), words: words), "Every month on the 1st")
        XCTAssertEqual(cadence(.monthly, interval: 1, startsOn: day("2026-12-31"), words: words),
                       "Every month on the 31st, or the last day of a shorter month")
        XCTAssertEqual(cadence(.weekly, interval: 2, startsOn: day("2026-12-04"), words: words), "Every 2 weeks on Friday")
        XCTAssertEqual(cadence(.yearly, interval: 1, startsOn: day("2026-12-25"), words: words), "Every year on 25 December")
        XCTAssertEqual(cadence(.daily, interval: 3, startsOn: day("2026-12-25"), words: words), "Every 3 days")
    }

    func testASeriesStartingInThePastSaysWhatHappensToThoseDates() {
        let summary = seriesSummary(.monthly, interval: 1, startsOn: day("2026-11-01"), endsOn: nil, today: day("2026-12-06"), words: words)
        XCTAssertEqual(summary, "Every month on the 1st, from Sunday 1 November 2026. Dates already past are added as planned, for you to mark as paid.")
        let ahead = seriesSummary(.monthly, interval: 1, startsOn: day("2026-12-25"), endsOn: day("2027-06-25"), today: day("2026-12-06"), words: words)
        XCTAssertEqual(ahead, "Every month on the 25th, from Friday 25 December 2026 until Friday 25 June 2027.")
    }

    func testASeriesCanStartAtMostAYearBack() {
        XCTAssertEqual(words.isoDay(earliestSeriesStart(today: day("2026-12-06"), calendar: words.calendar)), "2025-12-07")
    }

    // MARK: Statement files

    func testAnOfxFileIsKnownByItsNameOrItsHeader() {
        XCTAssertEqual(statementFormat(name: "nov.QFX", bytes: Data()), .ofx)
        XCTAssertEqual(statementFormat(name: "export.txt", bytes: Data("OFXHEADER:100\nDATA:OFXSGML".utf8)), .ofx)
        XCTAssertEqual(statementFormat(name: "statement.csv", bytes: Data("Date,Amount\n".utf8)), .csv)
        XCTAssertEqual(statementFormat(name: nil, bytes: Data()), .csv)
    }

    func testAFormSaysWhatIsMissingInOrder() {
        XCTAssertEqual(checkForm(MappingForm(), delimiter: .comma), .incomplete("Choose the column with the date."))
        XCTAssertEqual(checkForm(MappingForm(date: 0), delimiter: .comma), .incomplete("Choose the column with the description."))
        XCTAssertEqual(checkForm(MappingForm(date: 0, label: 1), delimiter: .comma), .incomplete("Choose the column with the amount."))
        XCTAssertEqual(checkForm(MappingForm(date: 0, isSplit: true, label: 1), delimiter: .comma), .incomplete("Choose the column for money in."))
        XCTAssertEqual(checkForm(MappingForm(date: 0, amount: 1, label: 1), delimiter: .comma),
                       .incomplete("The date, the description and the amount each need their own column."))
        XCTAssertEqual(checkForm(MappingForm(date: 0, amount: 2, label: 1, balance: 2), delimiter: .comma),
                       .incomplete("The payee, reference and balance can't share the date or amount column."))
    }

    func testACompleteFormBecomesTheMappingAndBackAgain() {
        let form = MappingForm(skipRows: 2, date: 0, dateFormat: .yearMonthDay, isSplit: true, moneyIn: 3, moneyOut: 2, label: 1, reference: 4, balance: 5)
        guard case .ready(let mapping) = checkForm(form, delimiter: .semicolon) else { return XCTFail("expected a mapping") }
        XCTAssertEqual(mapping.delimiter, .semicolon)
        XCTAssertEqual(mapping.amount, .split(moneyIn: 3, moneyOut: 2))
        XCTAssertEqual(mapping.skipRows, 2)
        XCTAssertEqual(formOf(mapping), form)
    }

    func testTheHeaderIsFoundBelowTheBanksPreambleAndTheColumnsByName() {
        let rows = [
            ["GCB Bank statement", "", "", "", ""],
            ["Statement date: 01/11/2026", "", "", "", ""],
            ["Value Date", "Narration", "Debit Amount", "Credit Amount", "Balance"],
            ["03/11/2026", "MTN airtime", "20.00", "", "980.00"],
            ["15/11/2026", "Salary", "", "4,500.00", "5,480.00"],
        ]
        let form = guessForm(rows)
        XCTAssertEqual(form, MappingForm(skipRows: 2, hasHeader: true, date: 0, dateFormat: .dayMonthYear, isSplit: true,
                                         moneyIn: 3, moneyOut: 2, label: 1, balance: 4))
        XCTAssertEqual(columnNames(rows, form: form), ["Value Date", "Narration", "Debit Amount", "Credit Amount", "Balance"])
        XCTAssertEqual(sampleLines(rows, form: form), [
            SampleLine(date: "03/11/2026", label: "MTN airtime", amount: "out 20.00"),
            SampleLine(date: "15/11/2026", label: "Salary", amount: "in 4,500.00"),
        ])
    }

    func testAnImportStartsFromTheSavedMappingOnlyWhenItsDatesRead() {
        let rows = [
            ["Date", "Description", "Amount", "Balance"],
            ["13/12/2026", "Transfer from Ama", "250.00", "1200.00"],
            ["25/12/2026", "Bolt ride", "-38.50", "1161.50"],
        ]
        let dayFirst = CsvMappingDto(delimiter: .comma, skipRows: 0, hasHeader: true, date: 0, dateFormat: .dayMonthYear,
                                     amount: .signed(column: 2), label: 1, counterparty: nil, reference: nil, balance: nil)
        let fits = csvStart(sniffed: CsvPreviewDto(delimiter: .comma, rows: rows, savedMapping: dayFirst), asSaved: nil)
        XCTAssertEqual(fits.form, formOf(dayFirst), "the saved form, even without the balance")

        var yearFirst = dayFirst
        yearFirst.dateFormat = .yearMonthDay
        let misfit = csvStart(sniffed: CsvPreviewDto(delimiter: .comma, rows: rows, savedMapping: yearFirst), asSaved: nil)
        XCTAssertEqual(misfit.form, guessForm(rows))
        XCTAssertEqual(misfit.form.dateFormat, .dayMonthYear)

        let none = csvStart(sniffed: CsvPreviewDto(delimiter: .comma, rows: rows, savedMapping: nil), asSaved: nil)
        XCTAssertEqual(none.form, guessForm(rows))
    }

    func testASavedDelimiterIsKeptWhenItsDatesReadAndDroppedWhenTheyDont() {
        let byComma = [["Date", "Description", "Amount"], ["13/12/2026", "Bolt ride", "-38.50"]]
        let bySemicolon = [["Date,Description,Amount"], ["13/12/2026,Bolt ride,-38.50"]]
        var semicolon = CsvMappingDto(delimiter: .semicolon, skipRows: 0, hasHeader: true, date: 0, dateFormat: .dayMonthYear,
                                      amount: .signed(column: 2), label: 1, counterparty: nil, reference: nil, balance: nil)

        // A day-first date followed by commas still reads: the date's own separators include them.
        let kept = csvStart(sniffed: CsvPreviewDto(delimiter: .comma, rows: byComma, savedMapping: semicolon),
                            asSaved: CsvPreviewDto(delimiter: .semicolon, rows: bySemicolon, savedMapping: semicolon))
        XCTAssertEqual(kept, CsvStart(delimiter: .semicolon, rows: bySemicolon, form: formOf(semicolon)))

        semicolon.dateFormat = .monthDayYear
        let dropped = csvStart(sniffed: CsvPreviewDto(delimiter: .comma, rows: byComma, savedMapping: semicolon),
                               asSaved: CsvPreviewDto(delimiter: .semicolon, rows: bySemicolon, savedMapping: semicolon))
        XCTAssertEqual(dropped, CsvStart(delimiter: .comma, rows: byComma, form: guessForm(byComma)))
    }

    func testAFileWithNoHeaderLeavesEveryColumnToChoose() {
        let rows = [["03/11/2026", "Airtime", "-20.00"]]
        let form = guessForm(rows)
        XCTAssertEqual(form, MappingForm(hasHeader: false))
        XCTAssertEqual(columnNames(rows, form: form), ["Column 1", "Column 2", "Column 3"])
    }

    func testTheDateOrderIsReadOffTheSamples() {
        XCTAssertEqual(guessDateFormat(["2026-11-03"]), .yearMonthDay)
        XCTAssertEqual(guessDateFormat(["11/03/2026", "11/25/2026"]), .monthDayYear)
        XCTAssertEqual(guessDateFormat(["03/11/2026", "25/11/2026"]), .dayMonthYear)
        XCTAssertEqual(guessDateFormat(["Nov 3, 2026"]), .monthDayYear)
        XCTAssertEqual(guessDateFormat([]), .dayMonthYear)
    }

    func testAnImportSaysWhatItReadAndWhatItLeftOut() {
        let imported = ImportedDto(read: 5, added: 3, alreadySeen: 2, problemCount: 3,
                                   problems: [LineProblemDto(lineNo: 7, reason: "no date in column 1")])
        XCTAssertEqual(importSummary(imported), "Read 5 lines: 3 are new, 2 were already imported.")
        XCTAssertEqual(problemLines(imported), ["Line 7: No date in column 1", "and 2 more"])
        XCTAssertEqual(importSummary(ImportedDto(read: 0, added: 0, alreadySeen: 0, problemCount: 0, problems: [])),
                       "No lines could be read from this file.")
    }
}
