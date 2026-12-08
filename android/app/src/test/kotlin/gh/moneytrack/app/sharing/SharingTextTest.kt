package gh.moneytrack.app.sharing

import java.time.Instant
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import uniffi.mt_ffi.PassphraseProblem
import uniffi.mt_ffi.PushBlocked
import uniffi.mt_ffi.ShareException
import uniffi.mt_ffi.SyncStall

class SharingTextTest {
    /** One of every way a shared-ledger call refuses. */
    private val everyRefusal: List<ShareException> = listOf(
        ShareException.SignIn(),
        ShareException.NoAccess("file-1"),
        ShareException.Missing("file-1"),
        ShareException.Busy(),
        ShareException.DriveFull(),
        ShareException.Offline("read slot", "timed out"),
        ShareException.Drive("read slot", 500u),
        ShareException.SlotTooLarge("file-1"),
        ShareException.Full(),
        ShareException.WrongKey("tag mismatch"),
        ShareException.NotShared(),
        ShareException.AlreadyShared(),
        ShareException.NotInvitation("bad prefix"),
        ShareException.InvitationTooNew(9u),
        ShareException.NotPassphrase(PassphraseProblem.TooLong),
        ShareException.WrongPassphrase(),
        ShareException.Ledger("join", "disk full"),
        ShareException.Failed("seal", "no randomness"),
    )

    @Test
    fun `every refusal gets a plain sentence that names no file or internal reason`() {
        for (refusal in everyRefusal) {
            val said = shareErrorText(refusal)
            assertTrue(said.endsWith("."), "“$said” is a sentence")
            assertFalse("file-1" in said || "timed out" in said || "disk full" in said, "“$said” keeps the detail for the log")
        }
        val distinct = everyRefusal.map(::shareErrorText).toSet()
        // Only Failed falls back to the plain "try again"; every other refusal says something of its own.
        assertEquals(everyRefusal.size, distinct.size)
    }

    @Test
    fun `a refusal tells the person what to do`() {
        assertTrue("Sign in to Google again" in shareErrorText(ShareException.SignIn()))
        assertTrue("Pick them again" in shareErrorText(ShareException.NoAccess("x")))
        assertTrue("Leave it first" in shareErrorText(ShareException.AlreadyShared()))
        assertTrue("Update the app" in shareErrorText(ShareException.InvitationTooNew(2u)))
        assertTrue("connection" in shareErrorText(ShareException.Offline("a", "b")))
    }

    @Test
    fun `anything that is not a share refusal is a plain try again`() {
        assertEquals("That didn't work. Try again.", shareFailureText(IllegalStateException("boom"), "test"))
        assertEquals(shareErrorText(ShareException.Busy()), shareFailureText(ShareException.Busy(), "test"))
    }

    @Test
    fun `a passphrase problem says which word or how many`() {
        assertEquals("The passphrase has 6 words. You've typed 4.", passphraseProblemText(PassphraseProblem.Count(4u, 6u)))
        assertEquals("Word 3 isn't one Moneytrack uses. Check its spelling.", passphraseProblemText(PassphraseProblem.Unknown(3u)))
        assertEquals("That's longer than any passphrase.", passphraseProblemText(PassphraseProblem.TooLong))
        assertEquals(
            passphraseProblemText(PassphraseProblem.Unknown(2u)),
            shareErrorText(ShareException.NotPassphrase(PassphraseProblem.Unknown(2u))),
        )
    }

    @Test
    fun `words are counted as the person sees them`() {
        assertEquals(0, typedWords(""))
        assertEquals(0, typedWords("   "))
        assertEquals(3, typedWords("apple  banana\tcherry"))
        assertEquals(3, typedWords(" apple, banana. cherry. "))
        assertEquals(2, typedWords("apple . banana"), "a full stop on its own is not a word")
        assertEquals(2, typedWords("éclair naïve"))
    }

    @Test
    fun `the hint counts up to the passphrase and says when there are too many`() {
        assertEquals("0 of 6 words", passphraseTypingText("", 6))
        assertEquals("6 of 6 words", passphraseTypingText("a b c d e f", 6))
        assertFalse(isTooManyWords("a b c d e f", 6))
        assertEquals("That's 7 words. The passphrase has 6.", passphraseTypingText("a b c d e f g", 6))
        assertTrue(isTooManyWords("a b c d e f g", 6))
    }

    @Test
    fun `an email address is checked for its shape only`() {
        assertNull(emailProblem("ama@example.com"))
        assertNull(emailProblem("  ama.mensah+money@gmail.com "))
        assertEquals("Enter their Google account's email address.", emailProblem("  "))
        assertEquals("That doesn't look like an email address.", emailProblem("ama"))
        assertEquals("That doesn't look like an email address.", emailProblem("ama@example"))
        assertEquals("That doesn't look like an email address.", emailProblem("ama mensah@example.com"))
    }

    @Test
    fun `a sync that did nothing says everything was up to date`() {
        assertEquals(listOf("Everything was already up to date."), syncReportText(report()))
    }

    @Test
    fun `a sync's report counts in plain words, singular and plural`() {
        assertEquals(
            listOf(
                "Sent 1 change.",
                "Received 3 changes.",
                "2 of your unsent changes were replaced by newer ones from another device.",
            ),
            syncReportText(report(pushed = 1u, received = 3u, overwritten = 2u)),
        )
        assertEquals(
            listOf("Sent 2 changes.", "1 of your unsent changes was replaced by a newer one from another device."),
            syncReportText(report(pushed = 2u, overwritten = 1u)),
        )
    }

    @Test
    fun `a blocked push leads, and each stall gets its own sentence`() {
        val said = syncReportText(
            report(
                received = 1u,
                restarted = true,
                blocked = PushBlocked.TooLarge("slot-a", 40_000_000u),
                stalls = listOf(SyncStall.Waiting("slot-b", "row r1"), SyncStall.TooNew("slot-c", 7u)),
            ),
        )
        assertEquals(5, said.size)
        assertEquals(blockedText(PushBlocked.TooLarge("slot-a", 1u)), said[0])
        assertTrue(said.contains("Received 1 change."))
        assertTrue(said.any { "everything it has again" in it })
        assertEquals(stallText(SyncStall.TooNew("slot-c", 7u)), said.last())
    }

    @Test
    fun `every stall and block is one sentence that names no slot`() {
        val stalls = listOf(
            SyncStall.Waiting("slot-x", "r"), SyncStall.Conflict("slot-x", "r"), SyncStall.Rejected("slot-x", "r"),
            SyncStall.Unreadable("slot-x", "r"), SyncStall.TooNew("slot-x", 2u), SyncStall.Forged("slot-x"),
            SyncStall.Clash("slot-x"), SyncStall.Rewound("slot-x", 4u, 2u), SyncStall.TooLarge("slot-x", 9u),
        )
        val blocks = listOf(PushBlocked.SlotTaken("slot-x"), PushBlocked.Unreadable("slot-x", "r"), PushBlocked.TooLarge("slot-x", 9u))
        val said = stalls.map(::stallText) + blocks.map(::blockedText)
        said.forEach { assertFalse("slot-x" in it, "“$it” names no slot") }
        assertEquals(said.size, said.toSet().size)
    }

    @Test
    fun `the last sync is dated in the phone's zone`() {
        assertEquals("Not synced yet.", lastSyncText(null, ZoneOffset.UTC))
        val last = LastSync(Instant.parse("2026-12-07T14:05:00Z"), emptyList())
        assertEquals("Last synced Monday 7 December 2026 at 14:05.", lastSyncText(last, ZoneOffset.UTC))
        assertEquals("Last synced Monday 7 December 2026 at 15:05.", lastSyncText(last, ZoneOffset.ofHours(1)))
    }

    @Test
    fun `the shared ledger says how many devices and whether this phone has its place`() {
        assertEquals(
            listOf("Up to 2 devices can share this ledger.", "This phone takes its place in the shared ledger at its first sync."),
            sharedLedgerText(sharedLedger()),
        )
        assertEquals("This phone has its place in the shared ledger.", sharedLedgerText(sharedLedger(ownSlot = "slot-a"))[1])
    }

    @Test
    fun `files out of reach point to the Picker, never to leaving`() {
        for (refusal in listOf(ShareException.NoAccess("f"), ShareException.Missing("f"))) {
            val said = shareErrorText(refusal)
            assertTrue("Pick" in said, said)
            assertFalse("leave" in said.lowercase(), said)
            assertTrue(offersPickAgain(refusal))
        }
        // The account reached a slot too large to read: only an updated app on its device helps.
        val tooLarge = shareErrorText(ShareException.SlotTooLarge("f"))
        assertFalse("pick" in tooLarge.lowercase(), tooLarge)
        assertTrue("updated Moneytrack" in tooLarge)
        assertFalse(offersPickAgain(ShareException.SlotTooLarge("f")))
        assertFalse(offersPickAgain(ShareException.Busy()))
        assertFalse(offersPickAgain(IllegalStateException()))
    }

    @Test
    fun `a full Drive says whose space to free, and a ledger failure claims nothing was undone`() {
        assertTrue("free up space" in shareErrorText(ShareException.DriveFull()))
        val ledger = shareErrorText(ShareException.Ledger("sync", "disk"))
        assertFalse("Nothing was shared" in ledger)
        assertTrue("already arrived stays" in ledger)
    }

    @Test
    fun `leaving or restoring says it waits only while a sync runs`() {
        assertEquals(WAITING_FOR_SYNC, waitingText(isBusy = true, isSyncRunning = true))
        assertNull(waitingText(isBusy = true, isSyncRunning = false))
        assertNull(waitingText(isBusy = false, isSyncRunning = true))
    }

    @Test
    fun `Google's first answer settles the token, asks for the person, or says sign in`() {
        val granted = authorizedOutcome(hasResolution = false, accessToken = "ya29.t", isInteractive = false)
        assertEquals("ya29.t", ((granted as Authorized.Done).result as TokenResult.Granted).token)
        assertIs<TokenResult.Failed>((authorizedOutcome(false, null, true) as Authorized.Done).result, "granted with no token")
        assertIs<TokenResult.Failed>((authorizedOutcome(false, "", true) as Authorized.Done).result)
        assertEquals(Authorized.ShowGoogle, authorizedOutcome(hasResolution = true, accessToken = null, isInteractive = true))
        assertEquals(Authorized.Done(TokenResult.NeedsSignIn), authorizedOutcome(hasResolution = true, accessToken = null, isInteractive = false))
    }

    @Test
    fun `Google's screen ends in a token, a refusal, or a failure`() {
        assertEquals("ya29.t", (resolvedOutcome(isOk = true) { "ya29.t" } as TokenResult.Granted).token)
        assertEquals(TokenResult.Declined, resolvedOutcome(isOk = false) { error("not read when the person closed it") })
        assertIs<TokenResult.Failed>(resolvedOutcome(isOk = true) { null })
    }

    @Test
    fun `the Picker may go only to Google's Picker hosts over https`() {
        assertTrue(isPickerNavigation("https", "localhost"))
        assertTrue(isPickerNavigation("https", "docs.google.com"))
        assertTrue(isPickerNavigation("https", "Accounts.Google.com"))
        assertTrue(isPickerNavigation("https", "apis.google.com"))
        assertTrue(isPickerNavigation("https", "drive.google.com"))
        assertTrue(isPickerNavigation("https", "doc-0s-a8.googleusercontent.com"))
        assertFalse(isPickerNavigation("http", "docs.google.com"))
        assertFalse(isPickerNavigation("https", "googleusercontent.com.evil.example"))
        assertFalse(isPickerNavigation("https", "evilgoogleusercontent.com"))
        assertFalse(isPickerNavigation("https", "example.com"))
        assertFalse(isPickerNavigation("intent", null))
        assertFalse(isPickerNavigation("javascript", null))
    }

    @Test
    fun `frames inside the Picker load whatever they need, the page itself does not`() {
        assertTrue(isPickerNavigation("about", null, isMainFrame = false))
        assertTrue(isPickerNavigation("blob", null, isMainFrame = false))
        assertTrue(isPickerNavigation("https", "example.com", isMainFrame = false))
        assertFalse(isPickerNavigation("https", "example.com", isMainFrame = true))
    }
}
