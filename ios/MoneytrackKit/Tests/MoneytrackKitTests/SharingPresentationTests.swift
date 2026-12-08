import XCTest
@testable import MoneytrackKit

/// What the shared ledger's screens say, and reading the Picker page's answer.
final class SharingPresentationTests: XCTestCase {
    private var words: DateWords {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return DateWords(calendar: calendar)
    }

    private func at(_ text: String) -> Date { ISO8601DateFormatter().date(from: text)! }

    private let everyShareError: [ShareError] = [
        .SignIn,
        .NoAccess(id: "slot-1"),
        .Missing(id: "slot-1"),
        .Busy,
        .DriveFull,
        .Offline(operation: "read a slot", reason: "timed out"),
        .Drive(operation: "read a slot", status: 500),
        .SlotTooLarge(id: "slot-1"),
        .Full,
        .WrongKey(reason: "tag mismatch"),
        .NotShared,
        .AlreadyShared,
        .NotInvitation(reason: "bad base64"),
        .InvitationTooNew(format: 9),
        .NotPassphrase(problem: .tooLong),
        .WrongPassphrase,
        .Ledger(operation: "join the shared ledger", reason: "disk full"),
        .Failed(operation: "seal the invitation", reason: "no randomness"),
    ]

    func testEveryShareErrorIsASentenceOfItsOwn() {
        let said = everyShareError.map(shareErrorText)
        for (error, text) in zip(everyShareError, said) {
            XCTAssertTrue(text.hasSuffix("."), "\(error) says \(text)")
            XCTAssertFalse(text.contains("slot-1"), "\(error) shows a Drive id")
        }
        // Ledger and Failed are the only two allowed to share the generic fallback.
        let specific = said.filter { $0 != somethingWentWrong }
        XCTAssertEqual(Set(specific).count, specific.count, "two failures say the same thing")
        XCTAssertEqual(shareErrorText(.Failed(operation: "x", reason: "y")), somethingWentWrong)
    }

    func testAFailureSaysWhatToDo() {
        XCTAssertEqual(shareErrorText(.Busy), "Google Drive is busy. Try again in a few minutes.")
        XCTAssertEqual(shareErrorText(.AlreadyShared), "This phone is already in a shared ledger. Leave it first.")
        XCTAssertTrue(shareErrorText(.Drive(operation: "write a slot", status: 503)).contains("(503)"))
    }

    func testAPassphraseThatCannotBeOneIsNamedAtOnce() {
        XCTAssertEqual(passphraseProblemText(.count(words: 4, expected: 6)), "The passphrase is 6 words; you've typed 4.")
        XCTAssertEqual(passphraseProblemText(.unknown(position: 3)), "Word 3 isn't one Moneytrack uses. Check its spelling.")
        XCTAssertEqual(passphraseProblemText(.tooLong), "That's longer than any passphrase. Check what you typed.")
        XCTAssertEqual(shareErrorText(.NotPassphrase(problem: .unknown(position: 2))), passphraseProblemText(.unknown(position: 2)))
    }

    func testClosingGoogleSignInSaysNothingAndOtherSignInFailuresSaySomething() {
        XCTAssertNil(sharingProblemText(GoogleAccessError.cancelled))
        XCTAssertEqual(sharingProblemText(GoogleAccessError.needsSignIn), "Sign in to Google again to keep sharing.")
        for error in [GoogleAccessError.scopeDeclined, .offline, .failed("boom")] {
            XCTAssertNotNil(sharingProblemText(error))
        }
        XCTAssertFalse(sharingProblemText(GoogleAccessError.failed("secret detail"))!.contains("secret detail"))
        XCTAssertEqual(sharingProblemText(CocoaError(.fileReadCorruptFile)), somethingWentWrong)
        XCTAssertEqual(sharingProblemText(ShareError.Busy), shareErrorText(.Busy))
    }

    func testAnEmailIsCheckedOnlyForWhatIsPlainlyWrong() {
        XCTAssertNil(sharingEmailProblem("ama@example.com"))
        XCTAssertNil(sharingEmailProblem("  ama.mensah+money@example.com.gh \n"))
        XCTAssertNil(sharingEmailProblem("kɔfi@example.com"), "Google decides about unicode, not this check")
        XCTAssertEqual(sharingEmailProblem("   "), "Enter the email address of their Google account.")
        for wrong in ["ama", "ama@", "@example.com", "ama@example", "ama@@example.com", "ama@.com", "ama@example.", "ama mensah@example.com"] {
            XCTAssertEqual(sharingEmailProblem(wrong), "That doesn't look like an email address.", wrong)
        }
    }

    func testThePassphraseCountFollowsTypingAndIgnoresPunctuation() {
        XCTAssertEqual(PassphraseCount("", expected: 6).text, "0 of 6 words")
        XCTAssertFalse(PassphraseCount("", expected: 6).isReady)
        XCTAssertEqual(PassphraseCount("apple  banana\tcherry", expected: 6).typed, 3)
        let full = PassphraseCount("apple, banana. cherry date , elder fig.", expected: 6)
        XCTAssertEqual(full.typed, 6)
        XCTAssertTrue(full.isReady)
        let over = PassphraseCount("a b c d e f g", expected: 6)
        XCTAssertFalse(over.isReady)
        XCTAssertEqual(over.text, "That's 7 words; the passphrase is 6.")
        XCTAssertEqual(PassphraseCount("one", expected: 1).text, "1 of 1 word")
    }

    func testTheStatusSaysHowManyPhonesAndWhetherThisOneHasItsPlace() {
        let waiting = SharedLedgerDto(folder: "f", slots: 8, slotIds: [], ownSlot: nil)
        XCTAssertEqual(slotsText(waiting), "Up to 8 phones can share this ledger. This phone takes its place at its first sync.")
        let placed = SharedLedgerDto(folder: "f", slots: 1, slotIds: ["s"], ownSlot: "s")
        XCTAssertEqual(slotsText(placed), "Up to 1 phone can share this ledger. This phone has its place.")
    }

    func testTheLastSyncIsSaidAsTodayOrADay() {
        let now = at("2026-12-07T15:00:00Z")
        XCTAssertEqual(lastSyncText(nil, now: now, words: words), "Not synced yet.")
        XCTAssertEqual(lastSyncText(at("2026-12-07T09:05:00Z"), now: now, words: words), "Last synced today at 09:05.")
        XCTAssertEqual(lastSyncText(at("2026-12-05T21:40:00Z"), now: now, words: words), "Last synced Saturday 5 December 2026 at 21:40.")
    }

    private func report(
        pushed: UInt32 = 0, received: UInt32 = 0, overwritten: UInt32 = 0, restarted: Bool = false,
        blocked: PushBlocked? = nil, stalls: [SyncStall] = []
    ) -> SyncReportDto {
        SyncReportDto(pushed: pushed, received: received, overwritten: overwritten, restarted: restarted, blocked: blocked, stalls: stalls)
    }

    func testASyncReportSaysWhatMoved() {
        XCTAssertEqual(syncReportLines(report()), ["Everything was already up to date."])
        XCTAssertEqual(syncReportLines(report(pushed: 1)), ["Sent 1 change."])
        XCTAssertEqual(syncReportLines(report(received: 4)), ["Received 4 changes."])
        XCTAssertEqual(syncReportLines(report(pushed: 3, received: 1)), ["Sent 3 changes and received 1."])
        XCTAssertEqual(syncReportLines(report(overwritten: 1)).last,
                       "1 of your unsent changes was replaced by a newer one from another phone.")
        XCTAssertEqual(syncReportLines(report(pushed: 2, overwritten: 2)),
                       ["Sent 2 changes.", "2 of your unsent changes were replaced by newer ones from another phone."])
    }

    func testARestartBlockOrStallIsSaidAndNeverCalledUpToDate() {
        let restarted = syncReportLines(report(restarted: true))
        XCTAssertEqual(restarted.count, 1)
        XCTAssertTrue(restarted[0].hasPrefix("This phone sent everything it has again"))

        let blocked = syncReportLines(report(received: 2, blocked: .slotTaken(slot: "s1")))
        XCTAssertEqual(blocked, ["Received 2 changes.", blockedText(.slotTaken(slot: "s1"))])

        let stalled = syncReportLines(report(stalls: [.waiting(slot: "s2", reason: "r"), .forged(slot: "s3")]))
        XCTAssertEqual(stalled, [stallText(.waiting(slot: "s2", reason: "r")), stallText(.forged(slot: "s3"))])
    }

    func testEveryBlockAndStallIsOneDistinctSentenceWithoutSlotIds() {
        let blocks: [PushBlocked] = [
            .slotTaken(slot: "slot-x"),
            .unreadable(slot: "slot-x", reason: "bad tag"),
            .tooLarge(slot: "slot-x", bytes: 40_000_000),
        ]
        let stalls: [SyncStall] = [
            .waiting(slot: "slot-x", reason: "r"),
            .conflict(slot: "slot-x", reason: "two limits on Food"),
            .rejected(slot: "slot-x", reason: "r"),
            .unreadable(slot: "slot-x", reason: "r"),
            .tooNew(slot: "slot-x", format: 9),
            .forged(slot: "slot-x"),
            .clash(slot: "slot-x"),
            .rewound(slot: "slot-x", had: 9, found: 3),
            .tooLarge(slot: "slot-x", bytes: 40_000_000),
        ]
        let said = blocks.map(blockedText) + stalls.map(stallText)
        XCTAssertEqual(Set(said).count, said.count)
        for text in said {
            XCTAssertFalse(text.contains("slot-x"), text)
            XCTAssertTrue(text.hasSuffix("."), text)
        }
        XCTAssertTrue(stallText(.conflict(slot: "s", reason: "two limits on Food")).contains("two limits on Food"),
                      "a conflict names the rows, for the person to settle")
    }

    // MARK: The Picker

    private let slots = ["slotA", "slotB", "slotC"]

    func testPickingEveryFileIsAllEvenWithExtrasOrInAnotherOrder() {
        XCTAssertEqual(pickerAnswer(#"{"action":"picked","ids":["slotC","slotA","slotB"]}"#, slotIds: slots), .pickedAll)
        XCTAssertEqual(pickerAnswer(#"{"action":"picked","ids":["slotA","slotB","slotC","other"]}"#, slotIds: slots), .pickedAll)
    }

    func testPickingSomeSaysHowManyOfHowMany() {
        XCTAssertEqual(pickerAnswer(#"{"action":"picked","ids":["slotA","other","slotA"]}"#, slotIds: slots),
                       .pickedSome(picked: 1, needed: 3))
        XCTAssertEqual(pickerAnswer(#"{"action":"picked","ids":[]}"#, slotIds: slots), .pickedSome(picked: 0, needed: 3))
        XCTAssertEqual(pickerAnswer(#"{"action":"picked"}"#, slotIds: slots), .pickedSome(picked: 0, needed: 3))
        XCTAssertEqual(pickerAnswerText(.pickedSome(picked: 1, needed: 3)),
                       "You picked 1 of the 3 files. Sharing needs every one of them: open the picker again and select them all.")
    }

    func testCancelledAndFailedAreReadWithTheirReason() {
        XCTAssertEqual(pickerAnswer(#"{"action":"cancelled"}"#, slotIds: slots), .cancelled)
        XCTAssertEqual(pickerAnswer(#"{"action":"failed","reason":"could not load Google's picker"}"#, slotIds: slots),
                       .failed("could not load Google's picker"))
        XCTAssertEqual(pickerAnswer(#"{"action":"failed"}"#, slotIds: slots), .failed("no reason given"))
    }

    func testAnAnswerThePageNeverSendsIsMalformed() {
        XCTAssertEqual(pickerAnswer(42, slotIds: slots), .malformed("the answer is not text"))
        XCTAssertEqual(pickerAnswer(["action": "picked"], slotIds: slots), .malformed("the answer is not text"))
        XCTAssertEqual(pickerAnswer("not json", slotIds: slots), .malformed("the answer is not the page's JSON"))
        XCTAssertEqual(pickerAnswer(#"{"ids":["slotA"]}"#, slotIds: slots), .malformed("the answer is not the page's JSON"))
        XCTAssertEqual(pickerAnswer(#"{"action":"picked","ids":"slotA"}"#, slotIds: slots), .malformed("the answer is not the page's JSON"))
        XCTAssertEqual(pickerAnswer(#"{"action":"loaded"}"#, slotIds: slots), .malformed("the action is loaded"))
    }

    func testOnlyPickingEverythingGoesUnremarked() {
        XCTAssertNil(pickerAnswerText(.pickedAll))
        let said = [PickerAnswer.pickedSome(picked: 0, needed: 2), .cancelled, .failed("gapi broke"), .malformed("odd json")]
            .compactMap(pickerAnswerText)
        XCTAssertEqual(Set(said).count, 4)
        XCTAssertFalse(said.contains { $0.contains("gapi broke") || $0.contains("odd json") }, "reasons are for the log")
    }

    func testThePickerIsOpenedWithItsSettingsAsJSONNothingCanBreakOutOf() throws {
        let hostile = #"tok"en\</script><script>alert(1)</script>"# + "\u{2028}\n"
        let request = PickerRequest(token: hostile, apiKey: "key'); evil(", appId: "123", fileIds: ["slotA", #"b"c"#])

        let script = try request.openScript()

        XCTAssertTrue(script.hasPrefix("openPicker({"))
        XCTAssertTrue(script.hasSuffix("});"))
        XCTAssertFalse(script.contains("</script>"), "a slash is escaped, so no closing tag")
        XCTAssertFalse(script.contains("\n"))
        let json = String(script.dropFirst("openPicker(".count).dropLast(2))
        let read = try JSONDecoder().decode(PickerRequest.Settings.self, from: Data(json.utf8))
        XCTAssertEqual(read, PickerRequest.Settings(token: hostile, apiKey: "key'); evil(", appId: "123", fileIds: ["slotA", #"b"c"#]))
    }

    func testAPickerRequestNeverPrintsItsToken() {
        let request = PickerRequest(token: "ya29.secret", apiKey: "k", appId: "1", fileIds: ["a", "b"])
        XCTAssertEqual(String(describing: request), "PickerRequest(2 files)")
        XCTAssertFalse("\(request)".contains("ya29"))
    }

    func testAFullDriveSaysWhoMustFreeSpaceAndALedgerFailureKeepsWhatArrived() {
        XCTAssertEqual(shareErrorText(.DriveFull),
                       "The Google Drive holding the shared ledger is full. Whoever started the shared ledger needs to free up space in it.")
        XCTAssertTrue(shareErrorText(.Ledger(operation: "sync", reason: "x")).contains("Anything already received is kept"))
        XCTAssertTrue(shareErrorText(.Missing(id: "s")).hasPrefix("This Google account can't find"))
    }

    func testAReportWithoutReasonsSaysTheSameLessAConflictsRows() {
        let report = SyncReportDto(
            pushed: 2, received: 3, overwritten: 1, restarted: true,
            blocked: .unreadable(slot: "slot-x", reason: "tag mismatch"),
            stalls: [.conflict(slot: "slot-x", reason: "Rent and Rent"), .rewound(slot: "slot-y", had: 9, found: 3)]
        )

        let kept = report.withoutReasons

        XCTAssertEqual(kept.pushed, 2)
        XCTAssertEqual(kept.overwritten, 1)
        let text = String(describing: kept)
        for secret in ["slot-x", "slot-y", "tag mismatch", "Rent"] { XCTAssertFalse(text.contains(secret), secret) }
        let lines = syncReportLines(kept)
        XCTAssertEqual(lines.count, syncReportLines(report).count)
        XCTAssertTrue(lines.contains("Some changes from another phone clash with entries here and are held back."))
    }

    func testGoogleSignInErrorsMapToWhatTheAppDoes() {
        let domain = GoogleSignInErrors.domain
        func error(_ code: Int, _ errorDomain: String = domain) -> NSError { NSError(domain: errorDomain, code: code) }

        XCTAssertEqual(GoogleSignInErrors.mapped(error(-5), while: .signingIn), .cancelled)
        XCTAssertEqual(GoogleSignInErrors.mapped(error(-4), while: .refreshing), .needsSignIn)
        XCTAssertEqual(GoogleSignInErrors.mapped(error(-11), while: .signingIn), .needsSignIn)
        XCTAssertEqual(GoogleSignInErrors.mapped(error(NSURLErrorNotConnectedToInternet, NSURLErrorDomain), while: .refreshing), .offline)
        XCTAssertEqual(GoogleSignInErrors.mapped(error(-1), while: .signingIn), .failed("com.google.GIDSignIn -1"))
        XCTAssertEqual(GoogleSignInErrors.mapped(error(-10, "org.openid.appauth.oauth_token"), while: .refreshing), .needsSignIn,
                       "a refresh Google refused needs the person")
        XCTAssertEqual(GoogleSignInErrors.mapped(error(-8), while: .signingIn),
                       .failed("Google says the scope was granted, yet the user lacks it"))
    }

    func testThePickersWebViewLoadsOnlyGoogleAndItsOwnPage() {
        for allowed in ["https://localhost/", "https://docs.google.com/picker?x=1", "https://ACCOUNTS.google.com/o",
                        "https://apis.google.com/js/api.js", "https://drive.google.com/", "https://lh3.googleusercontent.com/a",
                        "about:blank"] {
            XCTAssertTrue(isPickerURLAllowed(URL(string: allowed)!), allowed)
        }
        for refused in ["http://docs.google.com/", "https://evil.com/", "https://docs.google.com.evil.com/",
                        "https://googleusercontent.com.evil.com/", "https://evilgoogleusercontent.com/", "javascript:alert(1)",
                        "file:///etc/passwd", "about:srcdoc", "data:text/html,hi"] {
            XCTAssertFalse(isPickerURLAllowed(URL(string: refused)!), refused)
        }
    }

    func testOnlyAWindowsOwnPageIsHeldToTheAllowlist() {
        let evil = URL(string: "https://evil.com/")!
        XCTAssertFalse(isPickerNavigationAllowed(evil, isMainFrame: true), "the page itself cannot be steered away")
        XCTAssertFalse(isPickerNavigationAllowed(nil, isMainFrame: true))
        XCTAssertTrue(isPickerNavigationAllowed(URL(string: "https://docs.google.com/picker")!, isMainFrame: true))
        for frame in ["about:srcdoc", "blob:https://docs.google.com/1234", "data:text/html,hi", "https://evil.com/"] {
            XCTAssertTrue(isPickerNavigationAllowed(URL(string: frame)!, isMainFrame: false), frame)
        }
        XCTAssertTrue(isPickerNavigationAllowed(nil, isMainFrame: false))
    }

    func testOnlyThePickerPagesOwnMainFrameMayAnswer() {
        XCTAssertTrue(isPickerMessageTrusted(isMainFrame: true, originHost: "localhost"))
        XCTAssertFalse(isPickerMessageTrusted(isMainFrame: false, originHost: "localhost"))
        XCTAssertFalse(isPickerMessageTrusted(isMainFrame: true, originHost: "docs.google.com"))
    }

    func testTheInvitationFileHasItsOwnSuffix() {
        XCTAssertEqual(invitationFileName, "moneytrack-invitation.mtinvite")
        XCTAssertEqual(pickerBaseURL.scheme, "https")
    }
}
