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
}
