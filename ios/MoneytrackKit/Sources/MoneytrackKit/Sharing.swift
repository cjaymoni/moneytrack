import CoreImage
import CoreImage.CIFilterBuiltins
import Foundation

// The seams the shared ledger's screens work through: the store's sharing calls, Google's
// sign-in, what the app remembers between launches, and waiting out a burst of changes. Each
// is a protocol or a small type here so `SharingModel` can be tested without Drive, Google or
// a phone.

/// The shared-ledger calls on the store, as `crates/ffi/src/sharing.rs` exports them. The
/// generated `Store` already has every one; this names them so a test can stand in for it.
public protocol SharingStore: Sendable {
    /// The shared ledger this device is in, or `nil`.
    func sharedLedger() async throws -> SharedLedgerDto?
    /// Makes a shared ledger in the signed-in person's Drive and puts this device in it.
    func foundSharedLedger(accessToken: String) async throws -> SharedLedgerDto
    /// The invitation as text for a QR code. Holds the ledger's key: show it, never keep it.
    func invitationCode() async throws -> String
    /// The invitation sealed under passphrase words made up for it.
    func sealInvitation() async throws -> SealedInvitationDto
    /// Joins the shared ledger a scanned code names.
    func joinSharedLedger(code: String) async throws -> SharedLedgerDto
    /// Joins the shared ledger a sealed invitation names, opened with the typed words.
    func joinSealedSharedLedger(sealed: Data, passphrase: String) async throws -> SharedLedgerDto
    /// Leaves the shared ledger; rows stay, nothing in Drive changes.
    func leaveSharedLedger() async throws
    /// Shares the ledger's Drive folder with another Google account.
    func shareSharedLedger(accessToken: String, email: String) async throws
    /// Sends this device's changes and applies everyone else's.
    func syncSharedLedger(accessToken: String) async throws -> SyncReportDto
    /// The revision of the last committed write, which every change carries.
    func revision() -> UInt64
}

extension Store: SharingStore {}

extension Ledger {
    /// The store's shared-ledger calls.
    public var sharing: any SharingStore { store }

    /// How many words an invitation passphrase has, as the store counts them.
    public static var invitationPassphraseWordCount: Int { Int(invitationPassphraseWords()) }
}

/// The Drive scope sharing signs in for: only files this app made or the person picked.
public let driveFileScope = "https://www.googleapis.com/auth/drive.file"

/// An access token for Drive under `driveFileScope`, from the app's Google sign-in.
///
/// Main-actor bound because signing in presents Google's screens over the app's.
@MainActor
public protocol GoogleAccess: AnyObject {
    /// A fresh token. With `interactive` false nothing is shown: a sign-in that needs the
    /// person throws `GoogleAccessError.needsSignIn`. With it true the person may be asked to
    /// sign in or to grant the Drive scope; only do that when they pressed a button.
    ///
    /// `isRefused` says Drive refused the last token handed out. Google can still think that
    /// token good — access revoked while it had not expired — so the stored sign-in must not
    /// be handed back: sign out and sign in afresh, which needs the person.
    func accessToken(interactive: Bool, isRefused: Bool) async throws -> String
}

/// Why no token came back from Google's sign-in.
public enum GoogleAccessError: Error, Equatable, Sendable {
    /// Signing in needs the person, and this was a silent try.
    case needsSignIn
    /// The person closed Google's sign-in.
    case cancelled
    /// The person signed in but did not allow Drive access.
    case scopeDeclined
    /// Google could not be reached.
    case offline
    /// Anything else, with what went wrong, for the log.
    case failed(String)
}

/// What Google Sign-In's errors mean for sharing. The SDK's domain and codes are spelled out
/// here, rather than read from the SDK, so the mapping is tested without it.
public enum GoogleSignInErrors {
    /// `kGIDSignInErrorDomain`.
    public static let domain = "com.google.GIDSignIn"
    /// `kGIDSignInErrorCode…` values this app acts on.
    static let hasNoAuthInKeychain = -4
    static let canceled = -5
    static let scopesAlreadyGranted = -8
    static let refreshTokenExpired = -11

    /// What was being done when Google failed.
    public enum Step: Sendable {
        /// Showing the sign-in or the request for the Drive scope.
        case signingIn
        /// Refreshing the stored sign-in's token, without the person.
        case refreshing
    }

    /// `error` as the app acts on it: no connection is `.offline`, closing Google's screen is
    /// `.cancelled`, a sign-in Google no longer holds is `.needsSignIn`. Anything else while
    /// refreshing is Google refusing the stored sign-in, which also needs the person.
    public static func mapped(_ error: Error, while step: Step) -> GoogleAccessError {
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain { return .offline }
        if nsError.domain == domain {
            switch nsError.code {
            case canceled: return .cancelled
            case hasNoAuthInKeychain, refreshTokenExpired: return .needsSignIn
            case scopesAlreadyGranted: return .failed("Google says the scope was granted, yet the user lacks it")
            default: break
            }
        }
        return step == .refreshing ? .needsSignIn : .failed("\(nsError.domain) \(nsError.code)")
    }
}

/// What the app remembers about sharing between launches. Nothing in it is secret: which
/// Drive folders this phone's person has picked every file of, when the last sync ran, and
/// what it did in counts and the kinds of stop — never a row, a reason or an id.
public struct SharingMemory {
    private let defaults: UserDefaults

    /// Where the folders whose files were all picked are kept.
    static let pickedKey = "sharedLedgerPickedFolders"
    /// Where the time of the last sync that went through is kept.
    static let lastSyncKey = "sharedLedgerLastSyncAt"
    /// Where what the last sync did is kept, as `syncReportLines` says it without reasons.
    static let lastSyncLinesKey = "sharedLedgerLastSyncLines"

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    /// Whether every file in `folder` was picked, or made, by this phone's Google account.
    public func hasPicked(folder: String) -> Bool { picked.contains(folder) }

    /// Remembers that every file in `folder` can be reached.
    public func rememberPicked(folder: String) {
        defaults.set(Array(picked.union([folder])).sorted(), forKey: Self.pickedKey)
    }

    /// Forgets `folder`, after Drive said its files cannot be reached or the phone left it.
    public func forgetPicked(folder: String) {
        defaults.set(Array(picked.subtracting([folder])).sorted(), forKey: Self.pickedKey)
    }

    /// When the last sync went through, or `nil`.
    public var lastSyncAt: Date? {
        let seconds = defaults.double(forKey: Self.lastSyncKey)
        return seconds > 0 ? Date(timeIntervalSince1970: seconds) : nil
    }

    /// What the last sync did, a sentence a line, or `[]`.
    public var lastSyncLines: [String] { defaults.stringArray(forKey: Self.lastSyncLinesKey) ?? [] }

    /// Remembers when a sync of `folder` went through and what it did, the report's reasons
    /// left out: they can quote rows, and rows belong in the encrypted ledger, not in settings.
    /// Nothing is kept once `folder` is no longer picked: a sync still running when the phone
    /// is erased ends after this was cleared, and must not write it back. Returns whether it
    /// was kept.
    @discardableResult
    public func recordSync(at date: Date, report: SyncReportDto, folder: String) -> Bool {
        guard hasPicked(folder: folder) else { return false }
        defaults.set(date.timeIntervalSince1970, forKey: Self.lastSyncKey)
        defaults.set(syncReportLines(report.withoutReasons), forKey: Self.lastSyncLinesKey)
        return true
    }

    /// Forgets the last sync, after leaving.
    public func forgetLastSync() {
        defaults.removeObject(forKey: Self.lastSyncKey)
        defaults.removeObject(forKey: Self.lastSyncLinesKey)
    }

    /// Forgets everything here, after erasing the phone.
    public func clear() {
        forgetLastSync()
        defaults.removeObject(forKey: Self.pickedKey)
    }

    private var picked: Set<String> { Set(defaults.stringArray(forKey: Self.pickedKey) ?? []) }
}

/// Runs an action once a burst of pokes has gone quiet for `delay`: each poke starts the wait
/// again, so thirty edits in a minute make one sync, not thirty.
@MainActor
public final class Debouncer {
    private let delay: Duration
    private let sleep: @Sendable (Duration) async throws -> Void
    private var pending: Task<Void, Never>?

    /// `sleep` waits out the delay and throws once cancelled; tests pass one they control.
    public init(
        delay: Duration,
        sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
    ) {
        self.delay = delay
        self.sleep = sleep
    }

    /// Starts the wait again; `action` runs when it ends unpoked.
    public func poke(_ action: @escaping @MainActor () async -> Void) {
        pending?.cancel()
        let sleep = sleep
        let delay = delay
        pending = Task { @MainActor in
            do {
                try await sleep(delay)
            } catch {
                // Sleeping throws only when cancelled, which is a later poke or `cancel()`
                // taking over: nothing to report, and nothing to run.
                return
            }
            guard !Task.isCancelled else { return }
            await action()
        }
    }

    /// Drops the wait, if any; nothing runs.
    public func cancel() {
        pending?.cancel()
        pending = nil
    }
}

/// The contents of the file at `url`, or `nil` if it holds more than `most` bytes. Reads at most
/// one byte past the limit whatever the file says its size is, so a file that lies about it, or
/// a stream with none, cannot fill memory.
public func readCapped(_ url: URL, most: Int) throws -> Data? {
    let handle = try FileHandle(forReadingFrom: url)
    // Closing a handle only read from cannot lose anything; a failure there is no news.
    defer { try? handle.close() }
    let read = try handle.read(upToCount: most + 1) ?? Data()
    return read.count > most ? nil : read
}

/// A sealed invitation, kept so that printing or logging it never shows the passphrase.
public struct SealedInvitation: Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    /// The sealed bytes, safe to send.
    public let sealed: Data
    /// The words that open them: show them, never keep or send them.
    public let passphrase: String

    public init(_ dto: SealedInvitationDto) {
        sealed = dto.sealed
        passphrase = dto.passphrase
    }

    public var description: String { "SealedInvitation(\(sealed.count) bytes)" }
    public var debugDescription: String { description }
    public var customMirror: Mirror { Mirror(self, children: ["bytes": sealed.count]) }
}

/// Whether `change` touched anything the shared ledger carries. Inbox lines stay on the
/// phone that imported them, so a change to them alone is no reason to sync.
public func isSharedChange(_ change: ChangeDto) -> Bool {
    change.tables.contains { $0 != .inboxItems }
}

/// `text` as a QR code, each module `scale` pixels square, or `nil` if CoreImage could not
/// make one (text far too long for a code).
public func qrCodeImage(for text: String, scale: CGFloat = 10) -> CGImage? {
    let filter = CIFilter.qrCodeGenerator()
    filter.message = Data(text.utf8)
    // Medium correction: a phone screen shown to a camera is clean, and the code stays small
    // enough to scan from arm's length.
    filter.correctionLevel = "M"
    guard let output = filter.outputImage?.transformed(by: CGAffineTransform(scaleX: scale, y: scale)) else {
        return nil
    }
    return CIContext().createCGImage(output, from: output.extent)
}
