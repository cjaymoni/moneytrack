import Foundation
import Observation

/// The shared ledger as the screens see it: whether this phone is in one, what the last sync
/// did, and every step a person takes — starting one, inviting, joining, picking the files,
/// syncing and leaving.
///
/// Every step goes through `SharingStore` and `GoogleAccess`, so all of it is tested with fakes;
/// the views only show what is here and call these methods. Syncs never overlap from this side
/// (the store would queue them anyway, but a second one waiting behind the first is a sync
/// nobody asked for), and the rows a sync writes never start another. Only a step the person
/// started may show Google's sign-in: automatic syncs are silent, and when one needs the person
/// it sets `needsSignIn` instead.
@MainActor
@Observable
public final class SharingModel {
    /// Where this phone stands.
    public enum Phase: Equatable, Sendable {
        /// Not read yet.
        case loading
        /// In no shared ledger.
        case notShared
        /// In this one.
        case shared(SharedLedgerDto)
    }

    public private(set) var phase: Phase = .loading
    /// A step the person started is running; its buttons wait.
    public private(set) var isWorking = false
    public private(set) var isSyncing = false
    /// Leaving is running; it may be waiting for a sync to let go of the ledger.
    public private(set) var isLeaving = false
    /// When the last sync went through, kept between launches.
    public private(set) var lastSyncAt: Date?
    /// What the last sync did, a sentence a line, kept between launches without its reasons.
    public private(set) var lastSyncLines: [String] = []
    /// Why the last sync did not go through, said for the person, until one does.
    public private(set) var syncProblem: String?
    /// An automatic sync needed the person to sign in to Google again.
    public private(set) var needsSignIn = false
    /// This phone's Google account cannot reach every one of the shared ledger's files.
    public private(set) var isPickNeeded = false
    /// What went wrong with the last step the person started, said for them.
    public var problem: String?

    private let store: any SharingStore
    private let google: any GoogleAccess
    private let settings: GoogleSettings
    private let memory: SharingMemory
    private let now: () -> Date
    private let log: @Sendable (_ operation: String, _ detail: String) -> Void
    private let debouncer: Debouncer
    /// Drive refused the last token: the next sign-in must be a fresh one.
    private var isTokenRefused = false
    /// The store's revision when the last sync ended, whether or not it went through. Every
    /// change at or below it was written before then or by that sync itself — rows a failed
    /// sync applied stay applied — so none is a reason to sync again. A sync that failed is
    /// retried by the next trigger (coming to the front, Sync now, the next edit), not by its
    /// own rows.
    private var syncedThrough: UInt64 = 0
    /// The newest change waiting out the quiet spell.
    private var pendingRevision: UInt64 = 0
    /// When the last sync ended, whatever came of it.
    private var lastSyncEnded: Date?

    /// How long after the last local change an automatic sync runs.
    nonisolated public static let quietBeforeSync: Duration = .seconds(30)
    /// Coming to the front within this long of a sync ending syncs nothing: returning from
    /// Google's sign-in, Face ID or a glance at another app is no reason to.
    nonisolated public static let foregroundGap: TimeInterval = 60

    /// `debouncer` defaults to one waiting `quietBeforeSync`. `log` records what failed for
    /// whoever debugs it: `operation` is safe to show, `detail` may quote a person's rows and is
    /// kept private. Neither ever holds a token, passphrase or invitation code.
    public init(
        store: any SharingStore,
        google: any GoogleAccess,
        settings: GoogleSettings,
        memory: SharingMemory = SharingMemory(),
        debouncer: Debouncer? = nil,
        now: @escaping () -> Date = Date.init,
        log: @escaping @Sendable (_ operation: String, _ detail: String) -> Void
    ) {
        self.store = store
        self.google = google
        self.settings = settings
        self.memory = memory
        self.debouncer = debouncer ?? Debouncer(delay: Self.quietBeforeSync)
        self.now = now
        self.log = log
        lastSyncAt = memory.lastSyncAt
        lastSyncLines = memory.lastSyncLines
    }

    /// The shared ledger, when this phone is in one.
    public var shared: SharedLedgerDto? {
        guard case .shared(let shared) = phase else { return nil }
        return shared
    }

    // MARK: Reading

    /// Reads where this phone stands again. A failed read keeps what was shown and says so.
    public func refresh() async {
        do {
            show(try await store.sharedLedger())
        } catch {
            fail("read the shared ledger", error)
        }
    }

    private func show(_ shared: SharedLedgerDto?) {
        guard let shared else {
            phase = .notShared
            isPickNeeded = false
            needsSignIn = false
            return
        }
        phase = .shared(shared)
        isPickNeeded = !memory.hasPicked(folder: shared.folder)
    }

    // MARK: Starting and inviting

    /// Signs in and makes a new shared ledger in this person's Drive, then syncs in the
    /// background to claim this phone's place. The app made every file, so nothing needs
    /// picking. Returns whether it was made.
    public func startSharedLedger() async -> Bool {
        await working("found a shared ledger") {
            let token = try await self.token(interactive: true)
            let shared = try await self.store.foundSharedLedger(accessToken: token)
            self.memory.rememberPicked(folder: shared.folder)
            self.show(shared)
            // In the background, so the person goes on to invite someone meanwhile. The sync
            // reports through this model's state, so nothing is lost by not awaiting it.
            Task { await self.syncAutomatically() }
        }
    }

    /// Shares the ledger's Drive folder with the Google account at `email`. Returns whether it
    /// was shared; an address that cannot be one is refused before Google is asked.
    public func share(email: String) async -> Bool {
        if let refused = sharingEmailProblem(email) {
            problem = refused
            return false
        }
        let address = email.trimmingCharacters(in: .whitespacesAndNewlines)
        return await working("share the shared ledger's folder") {
            let token = try await self.token(interactive: true)
            try await self.store.shareSharedLedger(accessToken: token, email: address)
        }
    }

    /// The invitation as text for a QR code, or `nil` with `problem` set.
    public func invitationCode() async -> String? {
        var code: String?
        _ = await working("write the invitation") { code = try await self.store.invitationCode() }
        return code
    }

    /// The invitation sealed under passphrase words, or `nil` with `problem` set. Wrapped at
    /// once, so the words never print.
    public func sealInvitation() async -> SealedInvitation? {
        var sealed: SealedInvitation?
        _ = await working("seal the invitation") { sealed = SealedInvitation(try await self.store.sealInvitation()) }
        return sealed
    }

    // MARK: Joining

    /// Joins the shared ledger a scanned code names. Returns whether it joined; the files are
    /// picked next.
    public func join(code: String) async -> Bool {
        await working("join a shared ledger from a code") {
            self.show(try await self.store.joinSharedLedger(code: code))
        }
    }

    /// Joins the shared ledger a sealed invitation names, opened with the typed words.
    public func join(sealed: Data, passphrase: String) async -> Bool {
        await working("join a shared ledger from a file") {
            self.show(try await self.store.joinSealedSharedLedger(sealed: sealed, passphrase: passphrase))
        }
    }

    /// Signs in, the person having asked, and says what to open the Picker page with; `nil`
    /// with `problem` set when it cannot be opened.
    public func pickerRequest() async -> PickerRequest? {
        guard let shared else { return nil }
        var request: PickerRequest?
        _ = await working("sign in to pick the shared files") {
            let token = try await self.token(interactive: true)
            request = PickerRequest(
                token: token,
                apiKey: self.settings.pickerAPIKey,
                appId: self.settings.projectNumber,
                fileIds: shared.slotIds
            )
        }
        return request
    }

    /// Takes the Picker's answer. Every file picked is remembered for this folder and starts
    /// the first sync; anything less says why sharing needs them all.
    public func picked(_ answer: PickerAnswer) async {
        guard let shared else { return }
        switch answer {
        case .pickedAll:
            memory.rememberPicked(folder: shared.folder)
            isPickNeeded = false
            problem = nil
            await syncNow()
        case .failed(let reason), .malformed(let reason):
            log("pick the shared files", reason)
            problem = pickerAnswerText(answer)
        case .pickedSome, .cancelled:
            problem = pickerAnswerText(answer)
        }
    }

    // MARK: Syncing

    /// Syncs because the person asked: may show Google's sign-in.
    public func syncNow() async {
        problem = nil
        await sync(isInteractive: true)
    }

    /// Syncs because a change went quiet or a step finished. Never shows anything: one that
    /// needs the person sets `needsSignIn`.
    public func syncAutomatically() async {
        guard !needsSignIn, !isPickNeeded else { return }
        await sync(isInteractive: false)
    }

    /// Syncs because the app came to the front, unless a sync ended under `foregroundGap` ago.
    public func syncOnForeground() async {
        if let ended = lastSyncEnded, now().timeIntervalSince(ended) < Self.foregroundGap { return }
        await syncAutomatically()
    }

    /// Signs in again after an automatic sync needed it, then syncs. When Drive refused the
    /// token, the sign-in is a fresh one, so a token Google still holds is not handed back.
    public func signInAgain() async {
        let isSignedIn = await working("sign in to Google again") {
            _ = try await self.token(interactive: true)
        }
        guard isSignedIn else { return }
        needsSignIn = false
        await sync(isInteractive: true)
    }

    /// A write committed. Once changes have gone quiet for `quietBeforeSync`, syncs — unless a
    /// sync went through since, which sent them or wrote them itself.
    public func noteChange(_ change: ChangeDto) {
        guard shared != nil, isSharedChange(change), change.revision > syncedThrough else { return }
        pendingRevision = max(pendingRevision, change.revision)
        debouncer.poke { [weak self] in
            guard let self, self.pendingRevision > self.syncedThrough else { return }
            await self.syncAutomatically()
        }
    }

    /// Stops any sync waiting for changes to go quiet: the ledger is closing.
    public func stop() {
        debouncer.cancel()
    }

    /// Forgets everything kept about sharing on this phone: the ledger is being erased.
    public func forgetEverything() {
        debouncer.cancel()
        memory.clear()
    }

    /// A token from Google, asking for a fresh sign-in once Drive has refused one.
    private func token(interactive: Bool) async throws -> String {
        let token = try await google.accessToken(interactive: interactive, isRefused: isTokenRefused)
        if interactive { isTokenRefused = false }
        return token
    }

    /// Syncs only once the folder's files are picked: before then, or after Drive refused
    /// them, there is nothing this phone can reach, and nothing it would keep.
    private func sync(isInteractive: Bool) async {
        guard let shared, !isSyncing, memory.hasPicked(folder: shared.folder) else { return }
        isSyncing = true
        defer {
            isSyncing = false
            lastSyncEnded = now()
            syncedThrough = store.revision()
        }
        do {
            let token = try await token(interactive: isInteractive)
            let report = try await store.syncSharedLedger(accessToken: token)
            let at = now()
            // A sync whose files were forgotten while it ran is not shown as the last one.
            if memory.recordSync(at: at, report: report, folder: shared.folder) {
                lastSyncAt = at
                lastSyncLines = syncReportLines(report)
            }
            syncProblem = nil
            needsSignIn = false
            logStops(report)
            // The first sync claims a place; read it so the status says so.
            if shared.ownSlot == nil { await refresh() }
        } catch {
            syncFailed(error, in: shared)
        }
    }

    private func syncFailed(_ error: Error, in shared: SharedLedgerDto) {
        log("sync the shared ledger", String(describing: error))
        switch error {
        case ShareError.SignIn:
            isTokenRefused = true
            needsSignIn = true
            syncProblem = nil
        case GoogleAccessError.needsSignIn:
            needsSignIn = true
            syncProblem = nil
        case GoogleAccessError.cancelled:
            break
        case ShareError.NoAccess, ShareError.Missing:
            // Each can be a file this account cannot reach, so picking the files again is the
            // first thing to offer. A file too large to read was reached, so it is not here.
            memory.forgetPicked(folder: shared.folder)
            isPickNeeded = true
            syncProblem = sharingProblemText(error)
        default:
            syncProblem = sharingProblemText(error)
        }
    }

    /// Records why a sync sent nothing or stopped on a file, with the reasons the screen leaves
    /// out.
    private func logStops(_ report: SyncReportDto) {
        if let blocked = report.blocked { log("send this phone's changes", String(describing: blocked)) }
        for stall in report.stalls { log("read another phone's changes", String(describing: stall)) }
    }

    // MARK: Leaving

    /// Leaves the shared ledger: rows stay here, Drive is left as it is. Waits for a sync that
    /// is running; `isLeaving` with `isSyncing` says so. Returns whether it left.
    public func leave() async -> Bool {
        let folder = shared?.folder
        debouncer.cancel()
        isLeaving = true
        defer { isLeaving = false }
        return await working("leave the shared ledger") {
            try await self.store.leaveSharedLedger()
            if let folder { self.memory.forgetPicked(folder: folder) }
            self.memory.forgetLastSync()
            self.lastSyncAt = nil
            self.lastSyncLines = []
            self.syncProblem = nil
            self.show(nil)
        }
    }

    // MARK: Running a step

    /// Runs a step the person started, one at a time, turning a failure into `problem` and a
    /// log line. Returns whether it went through.
    private func working(_ operation: String, _ step: @MainActor () async throws -> Void) async -> Bool {
        guard !isWorking else { return false }
        isWorking = true
        problem = nil
        defer { isWorking = false }
        do {
            try await step()
            return true
        } catch {
            fail(operation, error)
            return false
        }
    }

    private func fail(_ operation: String, _ error: Error) {
        if case GoogleAccessError.cancelled = error { return }
        log(operation, String(describing: error))
        problem = sharingProblemText(error)
    }
}
