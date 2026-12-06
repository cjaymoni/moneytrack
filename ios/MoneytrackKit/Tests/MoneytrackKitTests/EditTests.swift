import XCTest
@testable import MoneytrackKit

/// Changing and deleting a ledger row: what a tap opens and how a row fills the entry sheet.
final class EditTests: XCTestCase {
    private var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    private func row(
        source: TxSource = .manual,
        transferId: String? = nil,
        counted: MoneyDto? = nil,
        status: TxStatus = .confirmed,
        counterparty: String? = "Auntie Muni",
        minor: Int64 = 150_050
    ) -> TransactionDto {
        let sync = SyncMetaDto(createdAt: "2026-12-01T00:00:00Z", updatedAt: "2026-12-01T00:00:00Z", deletedAt: nil, deviceId: "d")
        return TransactionDto(id: "row", accountId: "momo", direction: .in, amount: MoneyDto(minorUnits: minor, currency: "GHS"),
                              bookedAt: "2026-12-04T08:15:00Z", categoryId: "salary", label: "Pay", counterparty: counterparty,
                              note: nil, status: status, source: source, sourceRef: nil, externalId: nil, recurringId: nil,
                              transferId: transferId, counted: counted, sync: sync)
    }

    func testEachKindOfRowOpensItsOwnWay() {
        XCTAssertEqual(opening(for: row()), .edit)
        XCTAssertEqual(opening(for: row(source: .sms)), .edit)
        XCTAssertEqual(opening(for: row(transferId: "t1")), .move(transferId: "t1"))
        XCTAssertEqual(opening(for: row(source: .adjustment)), .correction)
        XCTAssertEqual(opening(for: row(counted: MoneyDto(minorUnits: 0, currency: "GHS"))), .correction)
    }

    func testARowFillsTheEntrySheetAndItsAmountReadsBackTheSame() {
        let draft = entryDraft(from: row())

        XCTAssertEqual(draft.direction, .in)
        XCTAssertEqual(draft.categoryId, "salary")
        XCTAssertEqual(draft.details.label, "Pay")
        XCTAssertEqual(draft.details.counterparty, "Auntie Muni")
        XCTAssertEqual(draft.details.day, ISO8601DateFormatter().date(from: "2026-12-04T08:15:00Z"))
        XCTAssertFalse(draft.details.isExpected)
        XCTAssertEqual(positiveAmount(draft.amount, currency: "GHS"), .read(150_050))
    }

    func testAPlannedRowWithNoCounterpartyStaysExpectedAndBlank() {
        let draft = entryDraft(from: row(status: .pending, counterparty: nil, minor: 5))

        XCTAssertTrue(draft.details.isExpected)
        XCTAssertEqual(draft.details.counterparty, "")
        XCTAssertEqual(positiveAmount(draft.amount, currency: "GHS"), .read(5))
    }

    func testARowLeftOnItsDayKeepsItsMomentAndAMovedOneTakesTheNewDays() {
        let original = ISO8601DateFormatter().date(from: "2026-12-04T08:15:00Z")!
        let sameDayNoon = ISO8601DateFormatter().date(from: "2026-12-04T12:00:00Z")!
        let nextDayNoon = ISO8601DateFormatter().date(from: "2026-12-05T12:00:00Z")!

        XCTAssertEqual(editedMoment(original: original, checked: sameDayNoon, calendar: calendar), original)
        XCTAssertEqual(editedMoment(original: original, checked: nextDayNoon, calendar: calendar), nextDayNoon)
    }

    func testTheDeleteQuestionNamesTheRowAndSaysWhatHappens() {
        XCTAssertEqual(deleteQuestion(label: "Trotro", amount: "−5.00"), "Delete Trotro, −5.00?")
        XCTAssertTrue(deleteConsequence(isPlanned: false).contains("balance"))
        XCTAssertTrue(deleteConsequence(isPlanned: true).contains("outlook"))
    }

    // MARK: Building the edit

    private let now = ISO8601DateFormatter().date(from: "2026-12-06T09:30:00Z")!

    private func check(_ amount: String = "1500.50", label: String = "Pay", day: String? = nil, noted: String? = nil,
                       expected: Bool = false) -> EditCheck {
        var stored = row()
        stored.note = noted
        var details = entryDraft(from: stored).details
        details.label = label
        if let day { details.day = ISO8601DateFormatter().date(from: day) }
        details.isExpected = expected
        return editRequest(row: stored, amount: amount, direction: .in, categoryId: "salary", details: details,
                           fallbackLabel: "Salary", now: now, calendar: calendar)
    }

    private func ready(_ verdict: EditCheck, file: StaticString = #filePath, line: UInt = #line) -> EditRequest? {
        guard case .ready(let request) = verdict else { XCTFail("expected a ready edit, got \(verdict)", file: file, line: line); return nil }
        return request
    }

    func testAnEditLeftOnItsDayKeepsItsMomentNoteAndVersion() throws {
        let request = try XCTUnwrap(ready(check(noted: "for November")))

        XCTAssertEqual(request.transactionId, "row")
        XCTAssertEqual(request.minorUnits, 150_050)
        XCTAssertEqual(request.currency, "GHS")
        XCTAssertEqual(request.bookedAt, ISO8601DateFormatter().date(from: "2026-12-04T08:15:00Z"))
        XCTAssertEqual(request.note, "for November", "a note no screen edits is carried, not erased")
        XCTAssertEqual(request.expectedUpdatedAt, "2026-12-01T00:00:00Z")
        XCTAssertEqual(request.counterparty, "Auntie Muni")
        XCTAssertEqual(request.categoryId, "salary")
        XCTAssertEqual(request.status, .confirmed)
    }

    func testAnEditMovedToAnotherDayTakesThatDaysNoon() throws {
        let request = try XCTUnwrap(ready(check(day: "2026-12-02T08:00:00Z")))
        XCTAssertEqual(request.bookedAt, ISO8601DateFormatter().date(from: "2026-12-02T12:00:00Z"))
    }

    func testAnEditMovedToTodayIsBookedNow() throws {
        let request = try XCTUnwrap(ready(check(day: "2026-12-06T07:00:00Z")))
        XCTAssertEqual(request.bookedAt, now)
    }

    func testABlankLabelFallsBackAndAStillToHappenRowIsPending() throws {
        let request = try XCTUnwrap(ready(check(label: "  ", expected: true)))
        XCTAssertEqual(request.label, "Salary")
        XCTAssertEqual(request.status, .pending)
    }

    func testABadAmountIsRefusedBeforeAnythingIsWritten() {
        XCTAssertEqual(check("0"), .refused("Enter an amount above zero."))
    }

    func testAGoneRowSaysSoAndARefusalSaysItsReason() {
        XCTAssertEqual(entryRefusal(StoreError.NotFound(entity: "transaction", id: "row"), "Try again."), entryGone)
        XCTAssertEqual(entryRefusal(StoreError.Conflict(entity: "transaction", reason: "this entry changed since you opened it"), "Try again."),
                       entryChanged)
        XCTAssertEqual(entryRefusal(StoreError.Invalid(entity: "transaction", reason: "the amount is in USD and the account holds GHS"), "Try again."),
                       "The amount is in USD and the account holds GHS.")
        XCTAssertEqual(entryRefusal(StoreError.Closed, "Try again."), "Try again.")
    }
}
