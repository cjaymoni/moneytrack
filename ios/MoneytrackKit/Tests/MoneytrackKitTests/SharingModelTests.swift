import XCTest
@testable import MoneytrackKit

/// Every step of the shared ledger, against a store and a Google sign-in that stand in for the
/// real ones.
@MainActor
final class SharingModelTests: XCTestCase {
    private var suite: String!
    private var store: FakeSharingStore!
    private var google: FakeGoogle!
    private var log: SharingLog!
    private var sleeper: ManualSleeper!
    private var memory: SharingMemory!
    private let syncedAt = Date(timeIntervalSince1970: 1_800_000_000)

    private let settings = GoogleSettings(info: [
        "GIDClientID": "123-abc.apps.googleusercontent.com",
        "GoogleProjectNumber": "123",
        "GooglePickerAPIKey": "picker-key",
    ])!

    private static let ledger = SharedLedgerDto(folder: "folder-1", slots: 3, slotIds: ["s1", "s2", "s3"], ownSlot: nil)
    private static let placed = SharedLedgerDto(folder: "folder-1", slots: 3, slotIds: ["s1", "s2", "s3"], ownSlot: "s1")

    override func setUp() async throws {
        suite = "SharingModelTests-\(UUID().uuidString)"
        memory = SharingMemory(defaults: UserDefaults(suiteName: suite)!)
        store = FakeSharingStore()
        google = FakeGoogle()
        log = SharingLog()
        sleeper = ManualSleeper()
    }

    override func tearDown() async throws {
        UserDefaults.standard.removePersistentDomain(forName: suite)
    }

    private func model() -> SharingModel {
        let log = log!
        return SharingModel(
            store: store,
            google: google,
            settings: settings,
            memory: memory,
            debouncer: Debouncer(delay: SharingModel.quietBeforeSync, sleep: sleeper.sleep),
            now: { [syncedAt] in syncedAt },
            log: { log.record("\($0): \($1)") }
        )
    }

    /// A model on a phone already in the shared ledger, its files picked.
    private func sharedModel(isPicked: Bool = true) async -> SharingModel {
        store.shared = Self.placed
        if isPicked { memory.rememberPicked(folder: Self.placed.folder) }
        let model = model()
        await model.refresh()
        return model
    }

    // MARK: Reading

    func testAPhoneInNoSharedLedgerSaysSo() async {
        let model = model()
        XCTAssertEqual(model.phase, .loading)

        await model.refresh()

        XCTAssertEqual(model.phase, .notShared)
        XCTAssertNil(model.shared)
        XCTAssertFalse(model.isPickNeeded)
    }

    func testAJoinedLedgerWhoseFilesWereNeverPickedAsksForThem() async {
        let picked = await sharedModel(isPicked: true)
        XCTAssertFalse(picked.isPickNeeded)
        memory.forgetPicked(folder: Self.placed.folder)

        let unpicked = model()
        await unpicked.refresh()

        XCTAssertEqual(unpicked.phase, .shared(Self.placed))
        XCTAssertTrue(unpicked.isPickNeeded)
    }

    func testAFailedReadKeepsWhatWasShownAndSaysSo() async {
        store.failing["sharedLedger"] = ShareError.Ledger(operation: "read the shared ledger", reason: "locked")
        let model = model()

        await model.refresh()

        XCTAssertEqual(model.phase, .loading)
        XCTAssertEqual(model.problem, shareErrorText(.Ledger(operation: "", reason: "")))
        XCTAssertEqual(log.said, [#"read the shared ledger: Ledger(operation: "read the shared ledger", reason: "locked")"#])
    }

    // MARK: Starting and inviting

    func testStartingSignsInFoundsRemembersTheFilesAndSyncsInTheBackground() async {
        let model = model()
        await model.refresh()

        let isStarted = await model.startSharedLedger()

        XCTAssertTrue(isStarted)
        XCTAssertEqual(model.phase, .shared(FakeSharingStore.founded))
        XCTAssertFalse(model.isPickNeeded, "this phone's app made every file")
        XCTAssertTrue(memory.hasPicked(folder: FakeSharingStore.founded.folder))
        await eventually { self.store.calls.contains("sync token-1") }
        XCTAssertEqual(google.asked.prefix(2), [true, false], "sign-in shown for the button, the sync silent")
        XCTAssertEqual(store.calls.first, "sharedLedger")
        XCTAssertTrue(store.calls.contains("found token-1"))
    }

    func testClosingGoogleSignInStartsNothingAndSaysNothing() async {
        google.interactiveError = GoogleAccessError.cancelled
        let model = model()
        await model.refresh()

        let isStarted = await model.startSharedLedger()

        XCTAssertFalse(isStarted)
        XCTAssertEqual(model.phase, .notShared)
        XCTAssertNil(model.problem)
        XCTAssertFalse(store.calls.contains { $0.hasPrefix("found") })
        XCTAssertTrue(log.said.isEmpty)
    }

    func testAStartTheStoreRefusesSaysWhyAndLogsTheOperation() async {
        store.failing["found"] = ShareError.AlreadyShared
        let model = model()

        let isStarted = await model.startSharedLedger()

        XCTAssertFalse(isStarted)
        XCTAssertEqual(model.problem, "This phone is already in a shared ledger. Leave it first.")
        XCTAssertEqual(log.said, ["found a shared ledger: AlreadyShared"])
        XCTAssertFalse(model.isWorking)
    }

    func testSharingTheFolderChecksTheAddressThenSharesItTrimmed() async {
        let model = await sharedModel()

        let isRefused = await model.share(email: "ama")
        XCTAssertFalse(isRefused)
        XCTAssertEqual(model.problem, "That doesn't look like an email address.")
        XCTAssertFalse(store.calls.contains { $0.hasPrefix("share ") })

        let isShared = await model.share(email: "  ama@example.com ")
        XCTAssertTrue(isShared)
        XCTAssertNil(model.problem)
        XCTAssertTrue(store.calls.contains("share token-1 ama@example.com"))
        XCTAssertEqual(google.asked, [true])
    }

    func testTheInvitationComesAsACodeOrSealed() async {
        let model = await sharedModel()

        let code = await model.invitationCode()
        let sealed = await model.sealInvitation()

        XCTAssertEqual(code, "MT1-code")
        XCTAssertEqual(sealed?.passphrase, "apple banana cherry date elder fig")
        XCTAssertTrue(google.asked.isEmpty, "an invitation needs no sign-in")
    }

    func testAnInvitationThatCannotBeMadeSaysWhy() async {
        store.failing["invitationCode"] = ShareError.NotShared
        let model = model()

        let code = await model.invitationCode()

        XCTAssertNil(code)
        XCTAssertEqual(model.problem, "This phone isn't in a shared ledger.")
    }

    // MARK: Joining and picking

    func testJoiningFromACodeLeavesTheFilesToPick() async {
        let model = model()
        await model.refresh()

        let isJoined = await model.join(code: "MT1-scanned")

        XCTAssertTrue(isJoined)
        XCTAssertEqual(model.phase, .shared(Self.ledger))
        XCTAssertTrue(model.isPickNeeded)
        XCTAssertTrue(store.calls.contains("join MT1-scanned"))
        XCTAssertFalse(store.calls.contains { $0.hasPrefix("sync") }, "no sync before the files are picked")
    }

    func testAPassphraseThatCannotBeOneIsSaidAtOnce() async {
        store.failing["joinSealed"] = ShareError.NotPassphrase(problem: .count(words: 4, expected: 6))
        let model = model()

        let isJoined = await model.join(sealed: Data([9]), passphrase: "a b c d")

        XCTAssertFalse(isJoined)
        XCTAssertEqual(model.problem, "The passphrase is 6 words; you've typed 4.")
        XCTAssertFalse(log.said.joined().contains("a b c d"), "a passphrase is never logged")
    }

    func testTheWrongWordsSayToCheckThem() async {
        store.failing["joinSealed"] = ShareError.WrongPassphrase
        let model = model()

        let isJoined = await model.join(sealed: Data([9]), passphrase: "a b c d e f")

        XCTAssertFalse(isJoined)
        XCTAssertEqual(model.problem, shareErrorText(.WrongPassphrase))
        XCTAssertEqual(model.phase, .loading)
    }

    func testThePickerOpensWithTheTokenTheProjectAndEverySlot() async {
        let model = await sharedModel(isPicked: false)

        let request = await model.pickerRequest()

        XCTAssertEqual(request?.token, "token-1")
        XCTAssertEqual(request?.apiKey, "picker-key")
        XCTAssertEqual(request?.appId, "123")
        XCTAssertEqual(request?.fileIds, ["s1", "s2", "s3"])
        XCTAssertEqual(google.asked, [true])
    }

    func testNoPickerOpensWithoutASharedLedgerOrASignIn() async {
        let unshared = model()
        await unshared.refresh()
        let none = await unshared.pickerRequest()
        XCTAssertNil(none)

        google.interactiveError = GoogleAccessError.scopeDeclined
        let model = await sharedModel(isPicked: false)
        let declined = await model.pickerRequest()
        XCTAssertNil(declined)
        XCTAssertEqual(model.problem, googleAccessText(.scopeDeclined))
    }

    func testPickingEveryFileRemembersTheFolderAndRunsTheFirstSync() async {
        let model = await sharedModel(isPicked: false)

        await model.picked(.pickedAll)

        XCTAssertFalse(model.isPickNeeded)
        XCTAssertTrue(memory.hasPicked(folder: "folder-1"))
        XCTAssertTrue(store.calls.contains("sync token-1"))
        XCTAssertEqual(model.lastSyncAt, syncedAt)
    }

    func testPickingFewerOrNoneSaysAllAreNeededAndSyncsNothing() async {
        let model = await sharedModel(isPicked: false)

        await model.picked(.pickedSome(picked: 2, needed: 3))
        XCTAssertEqual(model.problem, pickerAnswerText(.pickedSome(picked: 2, needed: 3)))
        XCTAssertTrue(model.isPickNeeded)

        await model.picked(.cancelled)
        XCTAssertEqual(model.problem, pickerAnswerText(.cancelled))

        XCTAssertFalse(store.calls.contains { $0.hasPrefix("sync") })
        XCTAssertFalse(memory.hasPicked(folder: "folder-1"))
        XCTAssertTrue(log.said.isEmpty, "the person choosing is not a failure")
    }

    func testAPickerThatFailedOrAnsweredOddlyIsLogged() async {
        let model = await sharedModel(isPicked: false)

        await model.picked(.failed("could not load Google's picker"))
        XCTAssertEqual(model.problem, pickerAnswerText(.failed("")))
        await model.picked(.malformed("the action is loaded"))
        XCTAssertEqual(model.problem, pickerAnswerText(.malformed("")))

        XCTAssertEqual(log.said, [
            "pick the shared files: could not load Google's picker",
            "pick the shared files: the action is loaded",
        ])
    }

    // MARK: Syncing

    func testASyncRecordsWhenAndWhatItDidAndReadsTheClaimedPlace() async {
        store.shared = Self.ledger
        memory.rememberPicked(folder: "folder-1")
        let report = SyncReportDto(pushed: 2, received: 1, overwritten: 0, restarted: true, blocked: nil, stalls: [])
        store.reports = [report]
        let model = model()
        await model.refresh()

        await model.syncNow()

        XCTAssertEqual(model.lastSyncLines, syncReportLines(report))
        XCTAssertEqual(memory.lastSyncLines, syncReportLines(report))
        XCTAssertEqual(model.lastSyncAt, syncedAt)
        XCTAssertEqual(memory.lastSyncAt, syncedAt)
        XCTAssertEqual(model.shared?.ownSlot, "s1", "the first sync's place is read back")
        XCTAssertFalse(model.isSyncing)
        XCTAssertEqual(google.asked, [true])
    }

    func testNothingSyncsBeforeTheFilesArePickedWhateverAsks() async {
        let model = await sharedModel(isPicked: false)
        XCTAssertTrue(model.isPickNeeded)

        await model.syncNow()
        await model.signInAgain()

        XCTAssertFalse(store.calls.contains { $0.hasPrefix("sync") })
        XCTAssertNil(model.lastSyncAt)
        XCTAssertNil(memory.lastSyncAt)
    }

    func testASyncWhoseFilesWereForgottenWhileItRanIsNeitherKeptNorShown() async {
        let model = await sharedModel()
        await model.syncNow()
        let earlier = model.lastSyncLines
        XCTAssertNotNil(model.lastSyncAt)
        let memory: SharingMemory = memory
        let folder = Self.placed.folder
        store.duringSync = { memory.forgetPicked(folder: folder) }
        let unkept = SyncReportDto(pushed: 2, received: 1, overwritten: 0, restarted: false, blocked: nil, stalls: [])
        store.reports = [unkept]
        XCTAssertNotEqual(syncReportLines(unkept), earlier)

        await model.syncNow()

        XCTAssertEqual(model.lastSyncLines, earlier, "the last sync kept is still the one shown")
        XCTAssertEqual(memory.lastSyncLines, earlier)
    }

    func testASyncRunningAcrossAnEraseKeepsAndShowsNothing() async {
        let memory: SharingMemory = memory
        let model = await sharedModel()
        store.duringSync = { memory.clear() }

        await model.syncNow()

        XCTAssertNil(model.lastSyncAt)
        XCTAssertEqual(model.lastSyncLines, [])
        XCTAssertNil(memory.lastSyncAt)
        XCTAssertEqual(memory.lastSyncLines, [])
    }

    func testABlockedOrStalledSyncLogsItsReasons() async {
        store.reports = [SyncReportDto(
            pushed: 0, received: 0, overwritten: 0, restarted: false,
            blocked: .tooLarge(slot: "s1", bytes: 9), stalls: [.forged(slot: "s2")]
        )]
        let model = await sharedModel()

        await model.syncAutomatically()

        XCTAssertEqual(log.said, [
            "send this phone's changes: tooLarge(slot: \"s1\", bytes: 9)",
            "read another phone's changes: forged(slot: \"s2\")",
        ])
        XCTAssertNil(model.syncProblem)
    }

    func testAnAutomaticSyncNeverShowsSignInAndAsksForItInstead() async {
        google.silentError = GoogleAccessError.needsSignIn
        let model = await sharedModel()

        await model.syncAutomatically()

        XCTAssertEqual(google.asked, [false])
        XCTAssertTrue(model.needsSignIn)
        XCTAssertNil(model.syncProblem)
        XCTAssertNil(model.problem)
        XCTAssertFalse(store.calls.contains { $0.hasPrefix("sync") })

        await model.syncAutomatically()
        XCTAssertEqual(google.asked, [false], "no more tries until the person signs in")

        google.silentError = nil
        await model.signInAgain()
        XCTAssertFalse(model.needsSignIn)
        XCTAssertEqual(google.asked, [false, true, true])
        XCTAssertTrue(store.calls.contains("sync token-1"))
    }

    func testDriveRefusingTheTokenAlsoAsksToSignInAgain() async {
        store.failing["sync"] = ShareError.SignIn
        let model = await sharedModel()

        await model.syncAutomatically()

        XCTAssertTrue(model.needsSignIn)
        XCTAssertNil(model.syncProblem)
    }

    func testLosingAccessToTheFilesAsksForThemToBePickedAgain() async {
        store.failing["sync"] = ShareError.NoAccess(id: "s2")
        let model = await sharedModel()

        await model.syncAutomatically()

        XCTAssertTrue(model.isPickNeeded)
        XCTAssertFalse(memory.hasPicked(folder: "folder-1"))
        XCTAssertEqual(model.syncProblem, shareErrorText(.NoAccess(id: "")))

        await model.syncAutomatically()
        XCTAssertEqual(store.calls.filter { $0.hasPrefix("sync") }.count, 1, "no automatic sync until they are picked")
    }

    func testAFailedSyncSaysWhyUntilOneGoesThrough() async {
        store.failing["sync"] = ShareError.Offline(operation: "read a slot", reason: "timed out")
        let model = await sharedModel()

        await model.syncAutomatically()
        XCTAssertEqual(model.syncProblem, shareErrorText(.Offline(operation: "", reason: "")))
        XCTAssertNil(model.lastSyncAt)
        XCTAssertEqual(log.said.first?.hasPrefix("sync the shared ledger: Offline"), true)

        store.failing["sync"] = nil
        await model.syncNow()
        XCTAssertNil(model.syncProblem)
        XCTAssertEqual(model.lastSyncAt, syncedAt)
    }

    func testTwoSyncsNeverRunAtOnce() async {
        let model = await sharedModel()
        let gate = Gate()
        store.gate = gate

        async let first: Void = model.syncNow()
        await eventually { self.store.calls.contains("sync token-1") }
        XCTAssertTrue(model.isSyncing)
        await model.syncAutomatically()
        await model.syncNow()
        await gate.open()
        await first

        XCTAssertEqual(store.calls.filter { $0.hasPrefix("sync") }.count, 1)
        XCTAssertFalse(model.isSyncing)
    }

    func testAQuietSpellAfterChangesRunsOneSilentSync() async {
        let model = await sharedModel()
        let change = ChangeDto(revision: 1, tables: [.transactions])

        model.noteChange(change)
        model.noteChange(change)
        model.noteChange(ChangeDto(revision: 2, tables: [.inboxItems]))
        model.noteChange(change)
        await eventually { self.sleeper.sleeping == 1 }
        XCTAssertEqual(sleeper.delays.last, .seconds(30))
        XCTAssertFalse(store.calls.contains { $0.hasPrefix("sync") })

        sleeper.wake()
        await eventually { self.store.calls.contains("sync token-1") }
        XCTAssertEqual(google.asked, [false])
        XCTAssertEqual(store.calls.filter { $0.hasPrefix("sync") }.count, 1)
    }

    func testChangesOnAPhoneInNoSharedLedgerOrToInboxLinesWaitForNothing() async {
        let unshared = model()
        await unshared.refresh()
        unshared.noteChange(ChangeDto(revision: 1, tables: [.transactions]))
        let shared = await sharedModel()
        shared.noteChange(ChangeDto(revision: 2, tables: [.inboxItems]))

        for _ in 0..<20 { await Task.yield() }

        XCTAssertEqual(sleeper.delays, [])
    }

    func testTheRowsASyncWritesNeverStartAnother() async {
        let model = await sharedModel()
        store.currentRevision = 10
        let gate = Gate()
        store.gate = gate

        async let first: Void = model.syncNow()
        await eventually { self.store.calls.contains("sync token-1") }
        // The sync's own rows arrive while it runs, and are only heard once it has ended.
        await gate.open()
        await first
        model.noteChange(ChangeDto(revision: 11, tables: [.transactions]))
        for _ in 0..<20 { await Task.yield() }

        XCTAssertEqual(sleeper.delays, [], "a change at the sync's own revision waits for nothing")
        XCTAssertEqual(store.calls.filter { $0.hasPrefix("sync") }.count, 1)
    }

    func testAChangeHeardDuringASyncThatSentItSyncsNothingAfterTheQuiet() async {
        let model = await sharedModel()
        store.currentRevision = 10
        let gate = Gate()
        store.gate = gate

        async let first: Void = model.syncNow()
        await eventually { self.store.calls.contains("sync token-1") }
        model.noteChange(ChangeDto(revision: 11, tables: [.transactions]))
        await eventually { self.sleeper.sleeping == 1 }
        await gate.open()
        await first
        sleeper.wake()
        for _ in 0..<20 { await Task.yield() }

        XCTAssertEqual(store.calls.filter { $0.hasPrefix("sync") }.count, 1)
    }

    func testAChangeAfterASyncStillSyncsAfterTheQuiet() async {
        let model = await sharedModel()
        store.currentRevision = 10
        await model.syncNow()

        model.noteChange(ChangeDto(revision: 12, tables: [.categories]))
        await eventually { self.sleeper.sleeping == 1 }
        sleeper.wake()

        await eventually { self.store.calls.filter { $0.hasPrefix("sync") }.count == 2 }
    }

    func testATokenDriveRefusedIsReplacedByAFreshSignIn() async {
        store.failing["sync"] = ShareError.SignIn
        let model = await sharedModel()

        await model.syncAutomatically()
        XCTAssertTrue(model.needsSignIn)
        store.failing["sync"] = nil

        await model.signInAgain()

        XCTAssertEqual(google.refused, [false, true, false], "the fresh sign-in is asked for once")
        XCTAssertEqual(store.calls.filter { $0.hasPrefix("sync") }, ["sync token-1", "sync token-2"])
        XCTAssertFalse(model.needsSignIn)
    }

    func testComingToTheFrontSoonAfterASyncSyncsNothing() async {
        var clock = Date(timeIntervalSince1970: 1_800_000_000)
        let log = log!
        store.shared = Self.placed
        memory.rememberPicked(folder: Self.placed.folder)
        let model = SharingModel(
            store: store, google: google, settings: settings, memory: memory,
            debouncer: Debouncer(delay: SharingModel.quietBeforeSync, sleep: sleeper.sleep),
            now: { clock }, log: { log.record("\($0): \($1)") }
        )
        await model.refresh()

        await model.syncOnForeground()
        clock += 59
        await model.syncOnForeground()
        XCTAssertEqual(store.calls.filter { $0.hasPrefix("sync") }.count, 1, "back from sign-in or Face ID")
        clock += 2
        await model.syncOnForeground()
        XCTAssertEqual(store.calls.filter { $0.hasPrefix("sync") }.count, 2)
    }

    func testAMissingFileAlsoAsksForThePickAgain() async {
        store.failing["sync"] = ShareError.Missing(id: "s2")
        let model = await sharedModel()

        await model.syncAutomatically()

        XCTAssertTrue(model.isPickNeeded)
        XCTAssertFalse(memory.hasPicked(folder: "folder-1"))
        XCTAssertEqual(model.syncProblem, shareErrorText(.Missing(id: "")))
    }

    func testAFileTooLargeToReadWasReachedSoNeedsNoPick() async {
        store.failing["sync"] = ShareError.SlotTooLarge(id: "s3")
        let model = await sharedModel()

        await model.syncAutomatically()

        XCTAssertFalse(model.isPickNeeded)
        XCTAssertTrue(memory.hasPicked(folder: "folder-1"))
        XCTAssertEqual(model.syncProblem, shareErrorText(.SlotTooLarge(id: "")))
        XCTAssertTrue(model.syncProblem?.contains("update Moneytrack") == true)
    }

    func testRowsAFailedSyncAppliedStartNoRetryOfTheirOwn() async {
        store.failing["sync"] = ShareError.Offline(operation: "read a slot", reason: "timed out")
        store.currentRevision = 20
        let model = await sharedModel()

        await model.syncAutomatically()
        // Rows it applied before failing arrive as changes at or below where it ended.
        model.noteChange(ChangeDto(revision: 20, tables: [.transactions]))
        for _ in 0..<20 { await Task.yield() }
        XCTAssertEqual(sleeper.delays, [], "the next trigger retries it, not its own rows")

        model.noteChange(ChangeDto(revision: 21, tables: [.transactions]))
        await eventually { self.sleeper.sleeping == 1 }
        store.failing["sync"] = nil
        sleeper.wake()
        await eventually { self.store.calls.filter { $0.hasPrefix("sync") }.count == 2 }
    }

    func testTheLastSyncIsShownAgainAfterALaunch() async {
        let report = SyncReportDto(pushed: 4, received: 0, overwritten: 0, restarted: false, blocked: nil, stalls: [])
        store.reports = [report]
        let first = await sharedModel()
        await first.syncNow()

        let next = model()

        XCTAssertEqual(next.lastSyncAt, syncedAt)
        XCTAssertEqual(next.lastSyncLines, ["Sent 4 changes."])
    }

    func testErasingForgetsWhatSharingKept() async {
        let model = await sharedModel()
        await model.syncNow()

        model.forgetEverything()

        XCTAssertFalse(memory.hasPicked(folder: "folder-1"))
        XCTAssertNil(memory.lastSyncAt)
    }

    func testLeavingWhileASyncRunsSaysItIsWaiting() async {
        let model = await sharedModel()
        let gate = Gate()
        store.gate = gate

        async let syncing: Void = model.syncNow()
        await eventually { self.store.calls.contains("sync token-1") }
        async let leaving = model.leave()
        await eventually { model.isLeaving }
        XCTAssertTrue(model.isSyncing, "what the screen reads as waiting for a sync")
        await gate.open()
        await syncing
        let isLeft = await leaving

        XCTAssertTrue(isLeft)
        XCTAssertFalse(model.isLeaving)
    }

    // MARK: Leaving

    func testLeavingForgetsTheFolderAndTheLastSync() async {
        let model = await sharedModel()
        await model.syncNow()
        XCTAssertNotNil(model.lastSyncAt)

        let isLeft = await model.leave()

        XCTAssertTrue(isLeft)
        XCTAssertEqual(model.phase, .notShared)
        XCTAssertNil(model.lastSyncAt)
        XCTAssertEqual(model.lastSyncLines, [])
        XCTAssertEqual(memory.lastSyncLines, [])
        XCTAssertNil(memory.lastSyncAt)
        XCTAssertFalse(memory.hasPicked(folder: "folder-1"))
        XCTAssertTrue(store.calls.contains("leave"))
    }

    func testALeaveThatFailsStaysShared() async {
        store.failing["leave"] = ShareError.Ledger(operation: "leave the shared ledger", reason: "disk full")
        let model = await sharedModel()

        let isLeft = await model.leave()

        XCTAssertFalse(isLeft)
        XCTAssertEqual(model.phase, .shared(Self.placed))
        XCTAssertTrue(memory.hasPicked(folder: "folder-1"))
        XCTAssertNotNil(model.problem)
    }
}

// MARK: Fakes

/// The store's sharing calls, in memory. Records each call with what it was given; the
/// operation named in `failing` throws its error instead.
final class FakeSharingStore: SharingStore, @unchecked Sendable {
    static let founded = SharedLedgerDto(folder: "folder-new", slots: 8, slotIds: (1...8).map { "n\($0)" }, ownSlot: nil)
    static let joined = SharedLedgerDto(folder: "folder-1", slots: 3, slotIds: ["s1", "s2", "s3"], ownSlot: nil)

    private let lock = NSLock()
    private var current: SharedLedgerDto?
    private var recorded: [String] = []
    private var failures: [String: Error] = [:]
    private var queued: [SyncReportDto] = []
    private var held: Gate?
    private var hook: (@Sendable () -> Void)?

    var shared: SharedLedgerDto? {
        get { lock.withLock { current } }
        set { lock.withLock { current = newValue } }
    }
    var calls: [String] { lock.withLock { recorded } }
    var failing: [String: Error] {
        get { lock.withLock { failures } }
        set { lock.withLock { failures = newValue } }
    }
    var reports: [SyncReportDto] {
        get { lock.withLock { queued } }
        set { lock.withLock { queued = newValue } }
    }
    /// Run by every sync just before it answers: what happens on the phone while Drive is busy.
    /// For something that has to wait on the test, use `gate`.
    var duringSync: (@Sendable () -> Void)? {
        get { lock.withLock { hook } }
        set { lock.withLock { hook = newValue } }
    }
    /// When set, every sync waits for it to open.
    var gate: Gate? {
        get { lock.withLock { held } }
        set { lock.withLock { held = newValue } }
    }

    private func call(_ operation: String, _ entry: String? = nil) throws {
        try lock.withLock {
            recorded.append(entry ?? operation)
            if let error = failures[operation] { throw error }
        }
    }

    func sharedLedger() async throws -> SharedLedgerDto? {
        try call("sharedLedger")
        return shared
    }

    func foundSharedLedger(accessToken: String) async throws -> SharedLedgerDto {
        try call("found", "found \(accessToken)")
        shared = Self.founded
        return Self.founded
    }

    func invitationCode() async throws -> String {
        try call("invitationCode")
        return "MT1-code"
    }

    func sealInvitation() async throws -> SealedInvitationDto {
        try call("seal")
        return SealedInvitationDto(sealed: Data([1, 2, 3]), passphrase: "apple banana cherry date elder fig")
    }

    func joinSharedLedger(code: String) async throws -> SharedLedgerDto {
        try call("join", "join \(code)")
        shared = Self.joined
        return Self.joined
    }

    func joinSealedSharedLedger(sealed: Data, passphrase: String) async throws -> SharedLedgerDto {
        // The passphrase is left out of the record: what is checked is that it reaches no log.
        try call("joinSealed", "joinSealed \(sealed.count) bytes")
        shared = Self.joined
        return Self.joined
    }

    func leaveSharedLedger() async throws {
        try call("leave")
        // As the store does, leaving waits for a sync that holds the ledger.
        if let gate { await gate.wait() }
        shared = nil
    }

    func shareSharedLedger(accessToken: String, email: String) async throws {
        try call("share", "share \(accessToken) \(email)")
    }

    /// The store's revision; each sync writes one more.
    var currentRevision: UInt64 {
        get { lock.withLock { written } }
        set { lock.withLock { written = newValue } }
    }
    private var written: UInt64 = 0

    func revision() -> UInt64 { currentRevision }

    func syncSharedLedger(accessToken: String) async throws -> SyncReportDto {
        try call("sync", "sync \(accessToken)")
        if let gate { await gate.wait() }
        duringSync?()
        currentRevision += 1
        if let ledger = shared, ledger.ownSlot == nil {
            shared = SharedLedgerDto(folder: ledger.folder, slots: ledger.slots, slotIds: ledger.slotIds, ownSlot: ledger.slotIds.first)
        }
        return lock.withLock {
            queued.isEmpty
                ? SyncReportDto(pushed: 0, received: 0, overwritten: 0, restarted: false, blocked: nil, stalls: [])
                : queued.removeFirst()
        }
    }
}

/// Google's sign-in, answering with a fixed token or the error set for the kind of try.
@MainActor
final class FakeGoogle: GoogleAccess {
    /// Each try's `interactive`, in order.
    private(set) var asked: [Bool] = []
    var silentError: Error?
    var interactiveError: Error?

    /// Each try's `isRefused`, in order.
    private(set) var refused: [Bool] = []
    /// The token handed out; a fresh sign-in after a refusal hands out the next one.
    private var issued = 1

    func accessToken(interactive: Bool, isRefused: Bool) async throws -> String {
        asked.append(interactive)
        refused.append(isRefused)
        if let error = interactive ? interactiveError : silentError { throw error }
        if isRefused {
            guard interactive else { throw GoogleAccessError.needsSignIn }
            issued += 1
        }
        return "token-\(issued)"
    }
}

/// Holds whoever waits until opened.
actor Gate {
    private var isOpen = false
    private var waiters: [CheckedContinuation<Void, Never>] = []

    func wait() async {
        if isOpen { return }
        await withCheckedContinuation { waiters.append($0) }
    }

    func open() {
        isOpen = true
        waiters.forEach { $0.resume() }
        waiters = []
    }
}

/// Records what the model logged.
final class SharingLog: @unchecked Sendable {
    private let lock = NSLock()
    private var lines: [String] = []
    func record(_ line: String) { lock.withLock { lines.append(line) } }
    var said: [String] { lock.withLock { lines } }
}
