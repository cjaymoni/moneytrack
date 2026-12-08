import XCTest
@testable import MoneytrackKit

/// The seams under the shared ledger's screens: the real store's sharing calls, what the app
/// remembers, waiting out a burst of changes, and the QR code.
final class SharingTests: XCTestCase {
    private var directory: URL!
    private var suite: String!

    override func setUpWithError() throws {
        directory = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        suite = "SharingTests-\(UUID().uuidString)"
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: directory)
        UserDefaults.standard.removePersistentDomain(forName: suite)
    }

    private func ledger() async throws -> Ledger {
        try await Ledger.open(at: directory.appendingPathComponent("ledger.db"), key: Data(repeating: 7, count: LedgerKey.byteCount))
    }

    // MARK: The real store

    func testANewLedgerIsInNoSharedLedgerAndHasNoInvitation() async throws {
        let sharing = try await ledger().sharing

        let shared = try await sharing.sharedLedger()
        XCTAssertNil(shared)
        do {
            _ = try await sharing.invitationCode()
            XCTFail("a ledger in no shared ledger made an invitation")
        } catch let error as ShareError {
            XCTAssertEqual(error, .NotShared)
        }
        try await sharing.leaveSharedLedger()
    }

    func testTheStoreRefusesWhatIsNotAnInvitationAndSaysHowManyWordsAPassphraseHas() async throws {
        let sharing = try await ledger().sharing

        do {
            _ = try await sharing.joinSharedLedger(code: "not an invitation")
            XCTFail("joined from nonsense")
        } catch let error as ShareError {
            guard case .NotInvitation = error else { return XCTFail("\(error)") }
        }
        do {
            // The bytes are read before the words, so damaged bytes are what is said.
            _ = try await sharing.joinSealedSharedLedger(sealed: Data([1, 2, 3]), passphrase: "only two")
            XCTFail("opened three bytes as a sealed invitation")
        } catch let error as ShareError {
            guard case .NotInvitation = error else { return XCTFail("\(error)") }
        }
        XCTAssertEqual(Ledger.invitationPassphraseWordCount, 6)
    }

    // MARK: Memory

    func testPickedFoldersAndTheLastSyncAreRememberedAndForgotten() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let memory = SharingMemory(defaults: defaults)

        XCTAssertFalse(memory.hasPicked(folder: "folder-1"))
        memory.rememberPicked(folder: "folder-1")
        memory.rememberPicked(folder: "folder-1")
        memory.rememberPicked(folder: "folder-2")
        XCTAssertTrue(SharingMemory(defaults: defaults).hasPicked(folder: "folder-1"), "kept between launches")
        memory.forgetPicked(folder: "folder-1")
        XCTAssertFalse(memory.hasPicked(folder: "folder-1"))
        XCTAssertTrue(memory.hasPicked(folder: "folder-2"))

        XCTAssertNil(memory.lastSyncAt)
        let at = Date(timeIntervalSince1970: 1_800_000_000)
        let report = SyncReportDto(pushed: 1, received: 0, overwritten: 0, restarted: false, blocked: nil,
                                   stalls: [.conflict(slot: "slot-x", reason: "Rent and Rent")])
        memory.recordSync(at: at, report: report, folder: "folder-2")
        let later = SharingMemory(defaults: defaults)
        XCTAssertEqual(later.lastSyncAt, at)
        XCTAssertEqual(later.lastSyncLines, syncReportLines(report.withoutReasons))
        XCTAssertFalse(later.lastSyncLines.joined().contains("Rent"), "no row is kept outside the ledger")
        memory.forgetLastSync()
        XCTAssertNil(memory.lastSyncAt)
        XCTAssertEqual(memory.lastSyncLines, [])
    }

    func testClearingForgetsEveryFolderAndTheLastSync() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let memory = SharingMemory(defaults: defaults)
        memory.rememberPicked(folder: "folder-1")
        memory.recordSync(at: Date(), report: SyncReportDto(pushed: 0, received: 0, overwritten: 0, restarted: false, blocked: nil, stalls: []), folder: "folder-1")

        memory.clear()

        XCTAssertFalse(memory.hasPicked(folder: "folder-1"))
        XCTAssertNil(memory.lastSyncAt)
        XCTAssertEqual(memory.lastSyncLines, [])
    }

    func testASyncEndingAfterAClearWritesNothingBack() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        let memory = SharingMemory(defaults: defaults)
        memory.rememberPicked(folder: "folder-1")
        memory.clear()

        let isKept = memory.recordSync(at: Date(), report: SyncReportDto(pushed: 0, received: 3, overwritten: 0, restarted: false, blocked: nil, stalls: []), folder: "folder-1")

        XCTAssertFalse(isKept)
        XCTAssertNil(memory.lastSyncAt)
        XCTAssertEqual(memory.lastSyncLines, [])
    }

    // MARK: Files and invitations

    func testAFileIsReadOnlyUpToItsCapWhateverItsSize() throws {
        let small = directory.appendingPathComponent("small.mtinvite")
        try Data(repeating: 1, count: 100).write(to: small)
        let exact = directory.appendingPathComponent("exact.mtinvite")
        try Data(repeating: 2, count: 64).write(to: exact)
        let large = directory.appendingPathComponent("large.mtinvite")
        try Data(repeating: 3, count: 65).write(to: large)
        let empty = directory.appendingPathComponent("empty.mtinvite")
        try Data().write(to: empty)

        XCTAssertNil(try readCapped(small, most: 64))
        XCTAssertEqual(try readCapped(exact, most: 64), Data(repeating: 2, count: 64))
        XCTAssertNil(try readCapped(large, most: 64))
        XCTAssertEqual(try readCapped(empty, most: 64), Data())
        XCTAssertThrowsError(try readCapped(directory.appendingPathComponent("missing"), most: 64))
    }

    func testASealedInvitationNeverPrintsItsWords() {
        let sealed = SealedInvitation(SealedInvitationDto(sealed: Data([1, 2, 3]), passphrase: "apple banana cherry date elder fig"))

        XCTAssertEqual(sealed.passphrase, "apple banana cherry date elder fig")
        var dumped = ""
        dump(sealed, to: &dumped)
        for text in [String(describing: sealed), String(reflecting: sealed), "\(sealed)", dumped] {
            XCTAssertFalse(text.contains("apple"), text)
        }
        XCTAssertEqual(String(describing: sealed), "SealedInvitation(3 bytes)")
    }

    // MARK: Changes

    func testOnlyAChangeToWhatIsSharedIsAReasonToSync() {
        XCTAssertTrue(isSharedChange(ChangeDto(revision: 1, tables: [.transactions])))
        XCTAssertTrue(isSharedChange(ChangeDto(revision: 2, tables: [.inboxItems, .categories])))
        XCTAssertFalse(isSharedChange(ChangeDto(revision: 3, tables: [.inboxItems])), "inbox lines stay on this phone")
        XCTAssertFalse(isSharedChange(ChangeDto(revision: 4, tables: [])))
    }

    @MainActor
    func testABurstOfPokesRunsTheActionOnceAfterItGoesQuiet() async {
        let sleeper = ManualSleeper()
        let debouncer = Debouncer(delay: .seconds(30), sleep: sleeper.sleep)
        let runs = Counter()

        for _ in 0..<3 { debouncer.poke { runs.add() } }
        await eventually { sleeper.sleeping == 1 }
        XCTAssertEqual(runs.value, 0, "nothing runs before the quiet")
        XCTAssertEqual(sleeper.delays.last, .seconds(30))

        sleeper.wake()
        await eventually { runs.value == 1 }

        debouncer.poke { runs.add() }
        await eventually { sleeper.sleeping == 1 }
        sleeper.wake()
        await eventually { runs.value == 2 }
    }

    @MainActor
    func testCancellingDropsTheWait() async {
        let sleeper = ManualSleeper()
        let debouncer = Debouncer(delay: .seconds(30), sleep: sleeper.sleep)
        let runs = Counter()

        debouncer.poke { runs.add() }
        await eventually { sleeper.sleeping == 1 }
        debouncer.cancel()
        await eventually { sleeper.sleeping == 0 }
        sleeper.wake()
        for _ in 0..<10 { await Task.yield() }

        XCTAssertEqual(runs.value, 0)
    }

    // MARK: The QR code

    func testAnInvitationBecomesASquareCodeLargeEnoughToScan() throws {
        let code = String(repeating: "MT1.abcdefghijklmnopqrstuvwxyz0123456789", count: 12)

        let image = try XCTUnwrap(qrCodeImage(for: code, scale: 4))

        XCTAssertEqual(image.width, image.height)
        XCTAssertGreaterThan(image.width, 100)
    }
}

/// Counts runs on the main actor.
@MainActor
final class Counter {
    private(set) var value = 0
    func add() { value += 1 }
}

/// A sleep the test ends: every sleeper waits until `wake()`, and throws once cancelled.
final class ManualSleeper: @unchecked Sendable {
    private let lock = NSLock()
    private var waiting: [UUID: CheckedContinuation<Void, Error>] = [:]
    private var cancelledFirst: Set<UUID> = []
    private var asked: [Duration] = []

    /// How many are asleep now.
    var sleeping: Int { lock.withLock { waiting.count } }
    /// Every delay asked for.
    var delays: [Duration] { lock.withLock { asked } }

    @Sendable
    func sleep(_ delay: Duration) async throws {
        let id = UUID()
        lock.withLock { asked.append(delay) }
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                let isCancelled = lock.withLock { () -> Bool in
                    if cancelledFirst.remove(id) != nil { return true }
                    waiting[id] = continuation
                    return false
                }
                if isCancelled { continuation.resume(throwing: CancellationError()) }
            }
        } onCancel: {
            let continuation = lock.withLock { () -> CheckedContinuation<Void, Error>? in
                if let continuation = waiting.removeValue(forKey: id) { return continuation }
                cancelledFirst.insert(id)
                return nil
            }
            continuation?.resume(throwing: CancellationError())
        }
    }

    /// Ends every sleep.
    func wake() {
        let woken = lock.withLock { () -> [CheckedContinuation<Void, Error>] in
            defer { waiting = [:] }
            return Array(waiting.values)
        }
        woken.forEach { $0.resume() }
    }
}

/// Waits, yielding, until `condition` holds; fails the test after about two seconds.
@MainActor
func eventually(_ condition: () -> Bool, file: StaticString = #filePath, line: UInt = #line) async {
    for _ in 0..<400 {
        if condition() { return }
        await Task.yield()
        try? await Task.sleep(for: .milliseconds(5))
    }
    XCTFail("the condition never held", file: file, line: line)
}
