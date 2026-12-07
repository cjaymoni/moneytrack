import XCTest
@testable import MoneytrackKit

/// What Settings says about backups and appearance.
final class SettingsTests: XCTestCase {
    private var words: DateWords {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return DateWords(calendar: calendar)
    }

    private func at(_ text: String) -> Date { ISO8601DateFormatter().date(from: text)! }

    func testAPassphraseIsCountedAfterComposingAndMustMatch() {
        XCTAssertEqual(passphraseProblem("short", confirmation: "short", fewest: 12), "Use at least 12 characters.")
        // Eleven letters and an accent typed as a separate mark compose to eleven characters.
        let decomposed = "kenkeyandfis" .replacingOccurrences(of: "s", with: "e\u{301}")
        XCTAssertEqual(decomposed.unicodeScalars.count, 13)
        XCTAssertEqual(passphraseProblem(decomposed, confirmation: decomposed, fewest: 13), "Use at least 13 characters.")
        XCTAssertEqual(passphraseProblem("kenkey and fish", confirmation: "kenkey and fis", fewest: 12), "The two passphrases don't match.")
        XCTAssertNil(passphraseProblem("kenkey and fish", confirmation: "kenkey and fish", fewest: 12))
    }

    func testABackupIsNamedByItsDayAndSaysWhatItHolds() {
        XCTAssertEqual(backupFileName(at("2026-12-06T09:00:00Z"), words: words), "moneytrack-backup-2026-12-06.mtbackup")
        let summary = BackupSummaryDto(writtenAt: "2026-12-02T10:00:00Z", schemaVersion: 3, accounts: 3, transactions: 412)
        XCTAssertEqual(backupSummaryText(summary, words: words), "From Wednesday 2 December 2026: 3 accounts and 412 transactions.")
        let one = BackupSummaryDto(writtenAt: "not a date", schemaVersion: 3, accounts: 1, transactions: 1)
        XCTAssertEqual(backupSummaryText(one, words: words), "It holds 1 account and 1 transaction.")
    }

    func testTheLastBackupLineNudgesAfterThirtyDays() {
        let now = at("2026-12-06T09:00:00Z")
        XCTAssertEqual(lastBackupText(nil, now: now, words: words), "Not backed up yet.")
        XCTAssertEqual(lastBackupText(at("2026-11-20T09:00:00Z"), now: now, words: words), "Last backed up Friday 20 November 2026.")
        XCTAssertEqual(lastBackupText(at("2026-10-01T09:00:00Z"), now: now, words: words),
                       "Last backed up Thursday 1 October 2026. It's time for a new one.")
    }

    func testANewerBackupSaysToUpdate() {
        XCTAssertEqual(backupRefusal(StoreError.SchemaTooNew(found: 9, known: 3), "fallback"), newerBackup)
        XCTAssertEqual(backupRefusal(StoreError.Closed, "fallback"), "fallback")
    }

    func testTheShareWarningCountsItemsAsAndroidDoes() {
        XCTAssertEqual(
            shareWarning(1),
            "Restoring this backup will send 1 item to everyone you share this ledger with, and they may not have seen them before."
        )
        XCTAssertTrue(shareWarning(3).hasPrefix("Restoring this backup will send 3 items to"))
    }

    func testAnAppearanceTheBuildDoesNotKnowIsAuto() {
        XCTAssertEqual(Appearance(stored: "dark"), .dark)
        XCTAssertEqual(Appearance(stored: nil), .auto)
        XCTAssertEqual(Appearance(stored: "sepia"), .auto)
        XCTAssertEqual(Appearance.allCases.map(\.label), ["Auto", "Light", "Dark"])
    }
}
