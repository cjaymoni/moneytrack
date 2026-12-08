import XCTest
@testable import MoneytrackKit

/// The round trip, from Swift: open a real encrypted database, write to it, and read a
/// balance back out of Rust.
///
/// This is the test phase 1a existed for. It runs against the macOS slice of the
/// XCFramework, so it takes a second rather than a simulator boot.
final class LedgerTests: XCTestCase {
    private var directory: URL!

    override func setUpWithError() throws {
        directory = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: directory)
    }

    private var path: URL { directory.appendingPathComponent("ledger.db") }
    private var key: Data { Data(repeating: 7, count: LedgerKey.byteCount) }

    func testABalanceComesBackFromRust() async throws {
        let ledger = try await Ledger.open(at: path, key: key)

        let account = try await ledger.openAccount(
            name: "Wallet",
            kind: .momo,
            currency: "GHS",
            openingMinorUnits: 25_000
        )
        _ = try await ledger.record(
            accountId: account.id,
            direction: .out,
            minorUnits: 4_050,
            currency: "GHS",
            label: "Trotro"
        )
        let balance = try await ledger.balance(of: account.id)

        XCTAssertEqual(balance.minorUnits, 20_950)
        XCTAssertEqual(balance.currency, "GHS")
        XCTAssertEqual(balance.plainText, "209.50")
    }

    func testTheFileIsEncryptedAtRest() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        _ = try await ledger.openAccount(
            name: "Kɔkɔɔ savings",
            kind: .bank,
            currency: "GHS",
            openingMinorUnits: 1
        )

        let raw = try Data(contentsOf: path)

        XCTAssertFalse(raw.starts(with: Array("SQLite format 3".utf8)),
                       "the database opens as a plain SQLite file")
        XCTAssertNil(raw.range(of: Data("Kɔkɔɔ savings".utf8)),
                     "an account name is readable in the file on disk")
    }

    func testTheWrongKeyIsRefused() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        _ = try await ledger.openAccount(
            name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 1
        )

        do {
            _ = try await Ledger.open(at: path, key: Data(repeating: 9, count: LedgerKey.byteCount))
            XCTFail("a ledger opened under the wrong key")
        } catch let error as StoreError {
            XCTAssertEqual(error, .Unreadable)
        }
    }

    func testAPendingRowIsTheForecastAndNotTheBalance() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        let account = try await ledger.openAccount(
            name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 25_000
        )

        _ = try await ledger.record(
            accountId: account.id,
            direction: .out,
            minorUnits: 90_000,
            currency: "GHS",
            label: "Rent",
            bookedAt: Date().addingTimeInterval(14 * 24 * 60 * 60),
            status: .pending
        )

        let confirmed = try await ledger.balance(of: account.id, basis: .confirmed)
        let projected = try await ledger.balance(of: account.id, basis: .projected)
        XCTAssertEqual(confirmed.minorUnits, 25_000)
        XCTAssertEqual(projected.minorUnits, -65_000)
    }

    func testAChangeReachesTheStream() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        var changes = ledger.changes().makeAsyncIterator()

        async let first = changes.next()
        _ = try await ledger.openAccount(
            name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 0
        )

        let change = await first
        XCTAssertEqual(change?.revision, 1)
        XCTAssertEqual(change?.tables, [.accounts])
    }

    func testAnIdThatIsNotAUuidNamesTheField() async throws {
        let ledger = try await Ledger.open(at: path, key: key)

        do {
            _ = try await ledger.balance(of: "wallet-1")
            XCTFail("a malformed id was accepted")
        } catch let error as StoreError {
            XCTAssertEqual(error, .Value(reason: "account_id is not a UUID: wallet-1"))
        }
    }

    // MARK: The wrappers added for the iPhone's management screens

    func testABackupRoundTripsAndTheWrongPassphraseIsRefused() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 10_000)
        _ = try await ledger.record(accountId: wallet.id, direction: .out, minorUnits: 500, currency: "GHS", label: "Trotro")
        let backup = directory.appendingPathComponent("b.mtbackup")
        let passphrase = "kenkey and fish stew"
        let written = try await ledger.backUp(to: backup, passphrase: passphrase)
        XCTAssertEqual(written.accounts, 1)
        XCTAssertEqual(written.transactions, 1)

        do {
            _ = try await Ledger.inspectBackup(at: backup, passphrase: "not the passphrase")
            XCTFail("a wrong passphrase must not open a backup")
        } catch StoreError.Unreadable {
            // As intended.
        }
        let inspected = try await Ledger.inspectBackup(at: backup, passphrase: passphrase).transactions
        XCTAssertEqual(inspected, 1)

        _ = try await ledger.record(accountId: wallet.id, direction: .out, minorUnits: 900, currency: "GHS", label: "Waakye")
        let afterWaakye = try await ledger.balance(of: wallet.id).minorUnits
        XCTAssertEqual(afterWaakye, 8_600)
        _ = try await ledger.restore(from: backup, passphrase: passphrase)
        let afterRestore = try await ledger.balance(of: wallet.id).minorUnits
        XCTAssertEqual(afterRestore, 9_500, "restoring puts back what the backup held, and only that")
    }

    func testARestoreThePersonAgreedToRestoresOntoAnotherPhone() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 10_000)
        let backup = directory.appendingPathComponent("b.mtbackup")
        let passphrase = "kenkey and fish stew"
        let written = try await ledger.backUp(to: backup, passphrase: passphrase)
        let other = try await Ledger.open(
            at: directory.appendingPathComponent("other.db"),
            key: Data(repeating: 8, count: LedgerKey.byteCount)
        )

        let restored = try await other.restoreSharingUnsent(from: backup, passphrase: passphrase)

        XCTAssertEqual(restored, written)
        let accounts = try await other.accounts()
        XCTAssertEqual(accounts.map(\.id), [wallet.id])
        XCTAssertEqual(accounts.first?.sync.deviceId, other.deviceId, "never sent, so it goes out as this phone's")
    }

    func testACountAddsOneAdjustmentThatDeletingTakesBack() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 10_000)
        let found = try await ledger.reconcile(accountId: wallet.id, counted: MoneyDto(minorUnits: 9_000, currency: "GHS"))
        guard case .adjusted(_, _, _, let adjustmentId) = CountResult(found) else { return XCTFail("expected an adjustment") }
        let afterCount = try await ledger.balance(of: wallet.id).minorUnits
        XCTAssertEqual(afterCount, 9_000)
        try await ledger.deleteTransaction(adjustmentId)
        let afterUndo = try await ledger.balance(of: wallet.id).minorUnits
        XCTAssertEqual(afterUndo, 10_000)
        let agreed = try await ledger.reconcile(accountId: wallet.id, counted: MoneyDto(minorUnits: 10_000, currency: "GHS"))
        XCTAssertEqual(CountResult(agreed), .agreed(counted: MoneyDto(minorUnits: 10_000, currency: "GHS")))
    }

    private var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    /// What the sheet would send for `row` with `amount` and `label` typed over it.
    private func request(_ row: TransactionDto, amount: String, label: String, counterparty: String = "") throws -> EditRequest {
        var details = entryDraft(from: row).details
        details.label = label
        details.counterparty = counterparty
        guard case .ready(let request) = editRequest(row: row, amount: amount, direction: row.direction, categoryId: row.categoryId,
                                                     details: details, fallbackLabel: nil, now: Date(), calendar: utc) else {
            throw EditDidNotCheck()
        }
        return request
    }

    /// Thrown, failing the test, when an edit a test means to write does not pass the checks.
    private struct EditDidNotCheck: Error {}

    func testAnEditChangesTheRowAndADeleteTakesItOut() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 10_000)
        let row = try await ledger.record(accountId: wallet.id, direction: .out, minorUnits: 1_000, currency: "GHS", label: "Trotro")

        let edited = try await ledger.editTransaction(try request(row, amount: "25", label: "Taxi", counterparty: "Kofi"))
        XCTAssertEqual(edited.id, row.id)
        XCTAssertEqual(edited.label, "Taxi")
        XCTAssertEqual(edited.counterparty, "Kofi")
        XCTAssertEqual(edited.bookedAt, row.bookedAt, "left on its day, the row keeps its moment")
        let afterEdit = try await ledger.balance(of: wallet.id).minorUnits
        XCTAssertEqual(afterEdit, 7_500)

        try await ledger.deleteTransaction(row.id)
        let afterDelete = try await ledger.balance(of: wallet.id).minorUnits
        XCTAssertEqual(afterDelete, 10_000)
        do {
            _ = try await ledger.transaction(row.id)
            XCTFail("a deleted row is not found")
        } catch {
            XCTAssertEqual(entryRefusal(error, "fallback"), entryGone)
        }
    }

    func testAnEditOverARowThatChangedMeanwhileComesBackWithTheRowAsItNowStands() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 10_000)
        let opened = try await ledger.record(accountId: wallet.id, direction: .out, minorUnits: 1_000, currency: "GHS", label: "Trotro")
        let meanwhile = try await ledger.editTransaction(try request(opened, amount: "10", label: "Taxi"))

        let outcome = await ledger.save(try request(opened, amount: "10", label: "Bus"), fallback: "fallback")

        XCTAssertEqual(outcome, .changed(meanwhile), "nothing written, and the row handed back as it now stands")
        let stored = try await ledger.transaction(opened.id)
        XCTAssertEqual(stored.label, "Taxi")

        // Saved again over what is there now, it goes through.
        let again = await ledger.save(try request(meanwhile, amount: "10", label: "Bus"), fallback: "fallback")
        guard case .saved(let written) = again else { return XCTFail("expected a save, got \(again)") }
        XCTAssertEqual(written.label, "Bus")
    }

    func testSavingARowDeletedMeanwhileSaysItIsGone() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 10_000)
        let opened = try await ledger.record(accountId: wallet.id, direction: .out, minorUnits: 1_000, currency: "GHS", label: "Trotro")
        try await ledger.deleteTransaction(opened.id)

        let outcome = await ledger.save(try request(opened, amount: "10", label: "Bus"), fallback: "fallback")

        XCTAssertEqual(outcome, .refused(entryGone))
    }

    func testEditingABalanceCorrectionIsRefusedWithAReason() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 10_000)
        let found = try await ledger.reconcile(accountId: wallet.id, counted: MoneyDto(minorUnits: 9_000, currency: "GHS"))
        let adjustment = try XCTUnwrap(found.adjustment)

        do {
            try await ledger.editTransaction(try request(adjustment, amount: "1", label: "x"))
            XCTFail("a correction is not edited")
        } catch {
            XCTAssertEqual(refusalOr(error, "fallback"), "A balance correction is undone and counted again, not edited.")
        }
    }

    func testFilingManyFilesThemAndLearnsThePayee() async throws {
        let ledger = try await Ledger.open(at: path, key: key)
        try await ledger.seedCategories()
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 0)
        for _ in 0..<2 {
            _ = try await ledger.record(accountId: wallet.id, direction: .out, minorUnits: 2_000, currency: "GHS", label: "Kwame Fuel")
        }
        let groups = groupByPayee(try await ledger.uncategorised())
        XCTAssertEqual(groups.count, 1)
        let transport = try await ledger.categories().first { $0.name == "Transport" }!
        let changed = try await ledger.fileMany(groups[0].rows.map(\.id), under: transport.id, remember: groups[0].lesson)
        XCTAssertEqual(changed, 2)
        let isAllFiled = try await ledger.uncategorised().isEmpty
        XCTAssertTrue(isAllFiled)
        let next = try await ledger.suggestCategory(label: "Kwame Fuel", counterparty: nil, direction: .out)
        XCTAssertEqual(next.categoryId, transport.id, "the payee was learned")
    }

    func testReportsAndInsightsReadTheMonth() async throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let ledger = try await Ledger.open(at: path, key: key)
        let wallet = try await ledger.openAccount(name: "Wallet", kind: .momo, currency: "GHS", openingMinorUnits: 0)
        let day = ISO8601DateFormatter().date(from: "2026-11-10T12:00:00Z")!
        _ = try await ledger.record(accountId: wallet.id, direction: .out, minorUnits: 4_500, currency: "GHS", label: "Waakye", bookedAt: day)
        let breakdown = try await ledger.breakdown(month: day, calendar: calendar)
        XCTAssertEqual(breakdown.first?.spending.total.minorUnits, 4_500)
        let daily = try await ledger.daily(month: day, calendar: calendar)
        XCTAssertEqual(daily.first.flatMap(biggestDay)?.date, "2026-11-10")
        let trend = try await ledger.trend(until: day, months: 6, calendar: calendar)
        XCTAssertEqual(trend.first?.months.count, 6)
        XCTAssertEqual(trend.first?.months.last?.month, "2026-11")
        let month = ReportChoice(today: day).period(DateWords(calendar: calendar))
        let csv = try await ledger.reportCsv(from: month.firstDay, through: month.lastDay, calendar: calendar)
        XCTAssertTrue(csv.contains("Waakye"))
        let report = try await ledger.report(from: month.firstDay, through: month.lastDay, calendar: calendar)
        XCTAssertEqual(report.sections.first?.rows.count, 1)
    }
}
