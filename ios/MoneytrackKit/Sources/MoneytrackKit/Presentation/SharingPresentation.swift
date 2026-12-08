import Foundation

// What the shared ledger's screens say: every failure as a sentence telling the person what
// to do, what a sync did, the invitation's notes, and reading the Picker page's answer.

// MARK: Standing words

/// Said in place of the screen when the build has no Google settings (`docs/google-setup.md`).
public let sharingNotSetUp = "Sharing isn't set up in this build."

/// Said, with a button, when an automatic sync needed the person to sign in.
public let signInAgainText = "Sign in to Google again to keep sharing"

/// Said on the joining screen: joining takes this phone's whole ledger along.
public let joinWarning =
    "Joining shares everything in Moneytrack on this phone with everyone in the shared ledger."

/// Said beside the QR code.
public let invitationCodeNote =
    "On the other phone, open Moneytrack, go to You, Settings, Shared ledger, Join, and scan this code. It unlocks the shared ledger, so show it only to the person you're inviting."

/// Said with the sealed invitation's passphrase.
public let invitationPassphraseNote =
    "Send the file any way you like, then tell them these words in person or on a call. Never send the words with the file: together they unlock the shared ledger."

/// Said when the phone is in a shared ledger whose files this Google account has not picked.
public let pickNeededText =
    "To sync, pick the shared ledger's files in Google Drive. Select every one of them."

/// Said under "Sync now" while it cannot run.
public let pickFirstText = "Pick the shared files first"

/// Said while leaving or restoring waits for a sync that holds the ledger.
public let waitingForSync = "Waiting for a sync to finish…"

/// The confirmation before leaving.
public let leaveWarning =
    "Everything stays on this phone, and nothing in Google Drive changes. The others keep what this phone has already sent."

/// The suffix every sealed invitation is saved under.
public let invitationExtension = "mtinvite"

/// The name a sealed invitation is shared under.
public let invitationFileName = "moneytrack-invitation.\(invitationExtension)"

/// The most an invitation file may hold: far beyond any sealed invitation.
public let mostInvitationBytes = 64 * 1024

/// How long the invitation's QR code stays up before the sheet closes itself: it holds the
/// ledger's key in the clear, so it is not left on a screen someone walked away from.
public let invitationShownFor: Duration = .seconds(180)

/// The base URL the Picker page loads under. Google's script wants an https origin; nothing is
/// ever fetched from it.
public let pickerBaseURL = URL(string: "https://localhost/")!

/// The name the Picker page posts its answer to.
public let pickerMessageHandler = "picker"

/// The hosts the Picker's web view may load, over https only: the page's own, and Google's for
/// the Picker, its script and the sign-in it checks. Anything else is refused, so the web view
/// holding a Drive token can never be steered to another site.
public let pickerHosts: Set<String> = ["localhost", "docs.google.com", "accounts.google.com", "apis.google.com", "drive.google.com"]

/// Whether the Picker's web view may load `url`: https to `pickerHosts` or any
/// `googleusercontent.com` host, and `about:blank`, which frames start as and which loads nothing.
public func isPickerURLAllowed(_ url: URL) -> Bool {
    if url.absoluteString == "about:blank" { return true }
    guard url.scheme?.lowercased() == "https", let host = url.host?.lowercased() else { return false }
    return pickerHosts.contains(host) || host.hasSuffix(".googleusercontent.com")
}

/// Whether the Picker's web view may follow a navigation to `url`. Only a window's own page is
/// held to `isPickerURLAllowed` — the Picker page's, or a popup's — as Android's
/// `shouldOverrideUrlLoading` sees only those. Frames inside a page load whatever Google's Picker
/// needs (`about:srcdoc`, `blob:`, any host): none can answer for the page, since
/// `isPickerMessageTrusted` takes only the localhost main frame. A navigation with no target
/// frame opens a window, and is checked like a page.
public func isPickerNavigationAllowed(_ url: URL?, isMainFrame: Bool) -> Bool {
    guard isMainFrame else { return true }
    guard let url else { return false }
    return isPickerURLAllowed(url)
}

/// Whether a message came from the Picker page itself: the main frame, loaded under
/// `pickerBaseURL`. A frame or window of Google's cannot answer for it.
public func isPickerMessageTrusted(isMainFrame: Bool, originHost: String) -> Bool {
    isMainFrame && originHost == pickerBaseURL.host
}

// MARK: Failures

/// What to tell the person when a sharing step failed, or `nil` when there is nothing to say
/// (they closed Google's sign-in themselves).
public func sharingProblemText(_ error: Error) -> String? {
    if let error = error as? ShareError { return shareErrorText(error) }
    if let error = error as? GoogleAccessError { return googleAccessText(error) }
    return somethingWentWrong
}

/// Said for a failure nothing more is known about.
public let somethingWentWrong = "Something went wrong. Try again."

/// Every way the store's sharing calls fail, as a sentence telling the person what to do.
public func shareErrorText(_ error: ShareError) -> String {
    switch error {
    case .SignIn:
        return "Google needs you to sign in again. Sign in, then try again."
    case .NoAccess:
        return "This Google account can't open the shared ledger's files. Pick them again, or sign in with the account the ledger was shared with."
    case .Missing:
        return "This Google account can't find one of the shared ledger's files. Pick them again; if that doesn't work, ask whoever started the shared ledger whether it was deleted or is no longer shared with you."
    case .Busy:
        return "Google Drive is busy. Try again in a few minutes."
    case .DriveFull:
        return "The Google Drive holding the shared ledger is full. Whoever started the shared ledger needs to free up space in it."
    case .Offline:
        return "Google Drive couldn't be reached. Check your connection and try again."
    case .Drive(_, let status):
        return "Google Drive gave an answer Moneytrack doesn't expect (\(status)). Try again later."
    case .SlotTooLarge:
        return "A file in the shared ledger is larger than Moneytrack writes, so syncing has stopped. Ask the others to update Moneytrack and sync."
    case .Full:
        return "Every place in this shared ledger is taken by other phones. Start a new shared ledger to share with this phone."
    case .WrongKey:
        return "The shared ledger's files don't open with this phone's invitation. Ask for a new invitation, or update Moneytrack if the others have a newer version."
    case .NotShared:
        return "This phone isn't in a shared ledger."
    case .AlreadyShared:
        return "This phone is already in a shared ledger. Leave it first."
    case .NotInvitation:
        return "That isn't a Moneytrack invitation, or it's damaged. Ask for a new one."
    case .InvitationTooNew:
        return "This invitation was made by a newer version of Moneytrack. Update the app, then try again."
    case .NotPassphrase(let problem):
        return passphraseProblemText(problem)
    case .WrongPassphrase:
        return "Those words don't open this invitation. Check them, or ask for a new invitation."
    case .Ledger:
        // A sync that fails here keeps what it had already applied, so this never says nothing
        // happened.
        return "The ledger on this phone couldn't be read or written. Anything already received is kept. Try again; if it keeps happening, restart Moneytrack."
    case .Failed:
        return somethingWentWrong
    }
}

/// Why typed words cannot be an invitation passphrase, before any slow work.
public func passphraseProblemText(_ problem: PassphraseProblem) -> String {
    switch problem {
    case .count(let words, let expected):
        return "The passphrase is \(counted(Int(expected), "word")); you've typed \(words)."
    case .unknown(let position):
        return "Word \(position) isn't one Moneytrack uses. Check its spelling."
    case .tooLong:
        return "That's longer than any passphrase. Check what you typed."
    }
}

/// What Google's sign-in failing means for the person.
public func googleAccessText(_ error: GoogleAccessError) -> String? {
    switch error {
    case .needsSignIn: return "\(signInAgainText)."
    case .cancelled: return nil
    case .scopeDeclined:
        return "Moneytrack needs permission to see the files it uses in your Google Drive. Sign in again and leave that permission ticked."
    case .offline: return "Google couldn't be reached. Check your connection and try again."
    case .failed: return "Google sign-in didn't work. Try again."
    }
}

// MARK: Forms

/// Why `email` cannot be a Google account's address, or `nil` if it might be. Google has the
/// last word; this only catches what is plainly not an address before Drive is asked.
public func sharingEmailProblem(_ email: String) -> String? {
    let trimmed = email.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmed.isEmpty { return "Enter the email address of their Google account." }
    let parts = trimmed.split(separator: "@", omittingEmptySubsequences: false)
    let isAddress = parts.count == 2
        && !parts[0].isEmpty
        && parts[1].contains(".")
        && !parts[1].hasPrefix(".")
        && !parts[1].hasSuffix(".")
        && !trimmed.contains(where: \.isWhitespace)
    return isAddress ? nil : "That doesn't look like an email address."
}

/// How far typing a passphrase has got, for the form to show as it is typed.
public struct PassphraseCount: Equatable, Sendable {
    /// Words typed so far.
    public let typed: Int
    /// Words a passphrase has.
    public let expected: Int

    /// Counts `text` as the store reads it: words split by spaces, a full stop or comma after
    /// a word not counting as one.
    public init(_ text: String, expected: Int) {
        let punctuation = CharacterSet(charactersIn: ".,")
        typed = text.split(whereSeparator: \.isWhitespace)
            .filter { !$0.unicodeScalars.allSatisfy(punctuation.contains) }
            .count
        self.expected = expected
    }

    /// Whether it is worth trying to open the invitation.
    public var isReady: Bool { typed == expected }

    /// `4 of 6 words`, or what is wrong once there are too many.
    public var text: String {
        if typed > expected { return "That's \(counted(typed, "word")); the passphrase is \(expected)." }
        return "\(typed) of \(counted(expected, "word"))"
    }
}

// MARK: Status

/// How many phones can share the ledger, and whether this one has its place yet.
public func slotsText(_ shared: SharedLedgerDto) -> String {
    let room = "Up to \(counted(Int(shared.slots), "phone")) can share this ledger."
    let own = shared.ownSlot == nil
        ? "This phone takes its place at its first sync."
        : "This phone has its place."
    return "\(room) \(own)"
}

/// When the last sync went through.
public func lastSyncText(_ last: Date?, now: Date, words: DateWords) -> String {
    guard let last else { return "Not synced yet." }
    if words.calendar.isDate(last, inSameDayAs: now) { return "Last synced today at \(words.time(last))." }
    return "Last synced \(words.long(last)) at \(words.time(last))."
}

/// What one sync did, a sentence a line: what moved, what was replaced, why nothing was sent,
/// and each other phone's file that stopped part way.
public func syncReportLines(_ report: SyncReportDto) -> [String] {
    var lines: [String] = []
    switch (report.pushed, report.received) {
    case (0, 0):
        if report.blocked == nil && report.stalls.isEmpty && !report.restarted {
            lines.append("Everything was already up to date.")
        }
    case (let sent, 0):
        lines.append("Sent \(counted(Int(sent), "change")).")
    case (0, let received):
        lines.append("Received \(counted(Int(received), "change")).")
    case (let sent, let received):
        lines.append("Sent \(counted(Int(sent), "change")) and received \(received).")
    }
    if report.restarted {
        lines.append("This phone sent everything it has again, as it does the first time or after moving to a new place.")
    }
    if report.overwritten == 1 {
        lines.append("1 of your unsent changes was replaced by a newer one from another phone.")
    } else if report.overwritten > 1 {
        lines.append("\(report.overwritten) of your unsent changes were replaced by newer ones from another phone.")
    }
    if let blocked = report.blocked { lines.append(blockedText(blocked)) }
    lines += report.stalls.map(stallText)
    return lines
}

extension SyncReportDto {
    /// The report with every reason, slot and size left out: what may be kept outside the
    /// encrypted ledger. Its lines say the same, less a conflict's rows.
    public var withoutReasons: SyncReportDto {
        SyncReportDto(
            pushed: pushed,
            received: received,
            overwritten: overwritten,
            restarted: restarted,
            blocked: blocked.map { blocked in
                switch blocked {
                case .slotTaken: return .slotTaken(slot: "")
                case .unreadable: return .unreadable(slot: "", reason: "")
                case .tooLarge: return .tooLarge(slot: "", bytes: 0)
                }
            },
            stalls: stalls.map { stall in
                switch stall {
                case .waiting: return .waiting(slot: "", reason: "")
                case .conflict: return .conflict(slot: "", reason: "")
                case .rejected: return .rejected(slot: "", reason: "")
                case .unreadable: return .unreadable(slot: "", reason: "")
                case .tooNew: return .tooNew(slot: "", format: 0)
                case .forged: return .forged(slot: "")
                case .clash: return .clash(slot: "")
                case .rewound: return .rewound(slot: "", had: 0, found: 0)
                case .tooLarge: return .tooLarge(slot: "", bytes: 0)
                }
            }
        )
    }
}

/// Why this phone sent nothing.
public func blockedText(_ blocked: PushBlocked) -> String {
    switch blocked {
    case .slotTaken:
        return "This phone sent nothing: another phone is using its place and no other place was free. It still received changes."
    case .unreadable:
        return "This phone sent nothing: its file in Google Drive couldn't be read, so it was left alone in case another phone needs it. It still received changes."
    case .tooLarge:
        return "This phone sent nothing: what it has written no longer fits its file in Google Drive. It still receives changes."
    }
}

/// One other phone's file that stopped part way, in one sentence.
public func stallText(_ stall: SyncStall) -> String {
    switch stall {
    case .waiting:
        return "Some changes from another phone are waiting for one that hasn't arrived yet; they'll be tried again next sync."
    case .conflict(_, let reason):
        if reason.isEmpty { return "Some changes from another phone clash with entries here and are held back." }
        return "Some changes from another phone clash with entries here and are held back (\(reason))."
    case .rejected:
        return "Some changes from another phone were refused and are held back. Update Moneytrack on both phones."
    case .unreadable:
        return "Another phone's file couldn't be read; it'll be tried again next sync."
    case .tooNew:
        return "Another phone runs a newer version of Moneytrack. Update this app to receive its changes."
    case .forged:
        return "A file in the shared ledger doesn't open with this ledger's key, so it was skipped. Someone may have changed it."
    case .clash:
        return "Another phone's file says this phone wrote it, so two phones are acting as one. Leave the shared ledger on one of them and invite it again."
    case .rewound:
        return "Another phone's file went back to an older copy; its changes will arrive once that phone syncs again."
    case .tooLarge:
        return "Another phone's file is too large to read, so it was skipped."
    }
}

// MARK: The Picker

/// What the Picker page is opened with. Holds an access token, so it never prints one.
public struct PickerRequest: Equatable, Sendable, Identifiable, CustomStringConvertible {
    public let token: String
    public let apiKey: String
    public let appId: String
    public let fileIds: [String]
    public let id = UUID()

    public init(token: String, apiKey: String, appId: String, fileIds: [String]) {
        self.token = token
        self.apiKey = apiKey
        self.appId = appId
        self.fileIds = fileIds
    }

    public var description: String { "PickerRequest(\(fileIds.count) files)" }

    /// The call that opens the Picker, its settings written as JSON so nothing in them can
    /// break out of the call: JSON is a JavaScript expression, and the encoder escapes every
    /// quote, backslash, slash and control character.
    public func openScript() throws -> String {
        let settings = Settings(token: token, apiKey: apiKey, appId: appId, fileIds: fileIds)
        guard let json = String(data: try JSONEncoder().encode(settings), encoding: .utf8) else {
            throw EncodingError.invalidValue(settings, .init(codingPath: [], debugDescription: "settings are not UTF-8"))
        }
        return "openPicker(\(json));"
    }

    /// The page's `openPicker` argument, as `shared/google-picker/picker.html` reads it.
    struct Settings: Codable, Equatable {
        let token: String
        let apiKey: String
        let appId: String
        let fileIds: [String]
    }
}

/// What the Picker page answered.
public enum PickerAnswer: Equatable, Sendable {
    /// Every slot file was picked.
    case pickedAll
    /// Some were, not all: `picked` of `needed`.
    case pickedSome(picked: Int, needed: Int)
    /// The person closed it.
    case cancelled
    /// The page or Google failed, with why, for the log.
    case failed(String)
    /// The page answered something this app does not read, for the log.
    case malformed(String)
}

/// Reads the page's one answer, `message` as the web view hands it over, against the slot
/// files the ledger has. Picking more than asked does no harm; every one asked must be there.
public func pickerAnswer(_ message: Any, slotIds: [String]) -> PickerAnswer {
    guard let text = message as? String else { return .malformed("the answer is not text") }
    guard let answer = try? JSONDecoder().decode(PickerMessage.self, from: Data(text.utf8)) else {
        return .malformed("the answer is not the page's JSON")
    }
    switch answer.action {
    case "picked":
        let picked = Set(answer.ids ?? []).intersection(slotIds).count
        return picked == Set(slotIds).count ? .pickedAll : .pickedSome(picked: picked, needed: Set(slotIds).count)
    case "cancelled":
        return .cancelled
    case "failed":
        return .failed(answer.reason ?? "no reason given")
    default:
        return .malformed("the action is \(answer.action)")
    }
}

/// What to tell the person after the Picker closed without every file picked, or `nil` when
/// it went through.
public func pickerAnswerText(_ answer: PickerAnswer) -> String? {
    switch answer {
    case .pickedAll:
        return nil
    case .pickedSome(let picked, let needed):
        return "You picked \(picked) of the \(needed) files. Sharing needs every one of them: open the picker again and select them all."
    case .cancelled:
        return "No files were picked. Sharing needs all of them; open the picker again when you're ready."
    case .failed:
        return "Google's file picker couldn't open. Check your connection and try again."
    case .malformed:
        return "Google's file picker gave an answer Moneytrack doesn't understand. Try again."
    }
}

/// The page's answer as it posts it.
private struct PickerMessage: Decodable {
    let action: String
    let ids: [String]?
    let reason: String?
}

private func counted(_ count: Int, _ noun: String) -> String { count == 1 ? "1 \(noun)" : "\(count) \(noun)s" }
