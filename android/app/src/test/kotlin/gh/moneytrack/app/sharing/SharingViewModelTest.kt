package gh.moneytrack.app.sharing

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.ui.NO_FILE_PICKER
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.time.Duration
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.PassphraseProblem
import uniffi.mt_ffi.ShareException

class SharingViewModelTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val viewModels = TestViewModels()
    private val directory: File = Files.createTempDirectory("moneytrack-sharing").toFile()
    private val syncScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val calls = FakeCalls()
    private val access = FakeAccess()
    private val store = MapStore()
    private val records = SharingRecords(store)
    private val sync = SharedSync(calls, access, records, syncScope, revision = { 0u })

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        syncScope.cancel()
        directory.deleteRecursively()
    }

    private fun sharing(
        googleAccess: GoogleAccess? = access,
        shownFor: Duration = Duration.ofMinutes(3),
    ) = viewModels.keep {
        SharingViewModel(calls, googleAccess, sync, records, directory.resolve("invitations"), PASSPHRASE_WORDS, invitationShownFor = shownFor)
    }

    private suspend fun <T> StateFlow<T>.reaches(test: (T) -> Boolean): T = withTimeout(5_000) { first(test) }

    /** Waits for the step under way, then returns where the flow is. */
    private suspend fun SharingViewModel.settled(): SharingStep {
        isBusy.reaches { !it }
        return step.value
    }

    /** A view model whose screen has read the ledger. */
    private suspend fun ready(googleAccess: GoogleAccess? = access, shownFor: Duration = Duration.ofMinutes(3)) =
        sharing(googleAccess, shownFor).also { it.state.reaches { state -> state != SharingState.Loading } }

    // ---------------------------------------------------------------------- state ----

    @Test
    fun `a build without Google settings says so and does nothing`() = runBlocking<Unit> {
        val viewModel = ready(googleAccess = null)
        assertEquals(SharingState.NotSetUp, viewModel.state.value)
        viewModel.start()
        viewModel.invite()
        assertFalse(viewModel.isBusy.value)
        assertTrue(calls.tokensUsed.isEmpty())
    }

    @Test
    fun `the screen shows whether this phone shares, and whether its files are picked`() = runBlocking<Unit> {
        assertEquals(SharingState.NotShared, ready().state.value)
        calls.shared = sharedLedger()
        assertEquals(SharingState.Shared(sharedLedger(), isPicked = false), ready().state.value)
        records.markPicked("folder-1")
        assertEquals(SharingState.Shared(sharedLedger(), isPicked = true), ready().state.value)
    }

    @Test
    fun `a ledger that cannot be read says so`() = runBlocking<Unit> {
        calls.failNext = ShareException.Ledger("read", "locked")
        assertEquals(SharingState.Unreadable(shareErrorText(ShareException.Ledger("a", "b"))), ready().state.value)
    }

    // ------------------------------------------------------------------- starting ----

    @Test
    fun `starting signs in, founds the ledger with the token, and asks who to share with`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.start()
        assertEquals(SharingStep.AskingEmail(isFounding = true), viewModel.settled())
        assertEquals("token-1", calls.tokensUsed.first())
        assertEquals(listOf(true), access.asked.take(1), "the person pressed the button, so Google may ask")
        assertTrue(records.isPicked("folder-1"), "this phone made the files, so it needs no Picker")
        assertEquals(SharingState.Shared(sharedLedger(), isPicked = true), viewModel.state.value)
    }

    @Test
    fun `a sign-in the person closed founds nothing`() = runBlocking<Unit> {
        access.answer = TokenResult.Declined
        val viewModel = ready()
        viewModel.start()
        assertEquals(SharingStep.Idle, viewModel.settled())
        assertEquals(SIGN_IN_DECLINED, viewModel.problem.value)
        assertTrue(calls.tokensUsed.isEmpty())
        assertEquals(SharingState.NotShared, viewModel.state.value)
    }

    @Test
    fun `a sign-in Google could not show is said plainly`() = runBlocking<Unit> {
        access.answer = TokenResult.Failed(IOException("offline"))
        val viewModel = ready()
        viewModel.start()
        viewModel.settled()
        assertEquals(SIGN_IN_FAILED, viewModel.problem.value)
    }

    @Test
    fun `a refused founding ends the flow and says what to do`() = runBlocking<Unit> {
        val viewModel = ready()
        calls.failNext = ShareException.Busy()
        viewModel.start()
        assertEquals(SharingStep.Idle, viewModel.settled())
        assertEquals(shareErrorText(ShareException.Busy()), viewModel.problem.value)
    }

    @Test
    fun `an address that cannot be one is refused before Google is asked`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.start()
        viewModel.settled()
        viewModel.shareWith("ama")
        assertEquals(SharingStep.AskingEmail(isFounding = true, problem = "That doesn't look like an email address."), viewModel.step.value)
        assertTrue(calls.sharedWith.isEmpty())
    }

    @Test
    fun `sharing the new ledger goes on to its invitation`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.start()
        viewModel.settled()
        viewModel.shareWith("  ama@example.com ")
        val shown = viewModel.settled()
        assertEquals(listOf("ama@example.com"), calls.sharedWith)
        assertIs<SharingStep.ShowingCode>(shown)
        assertEquals(calls.code, shown.code)
    }

    @Test
    fun `a refused share stays on the address with the reason`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.start()
        viewModel.settled()
        // Founding starts the first sync; let it end so the failure is the share's.
        withTimeout(5_000) { sync.status.first { it.last != null } }
        calls.failNext = ShareException.Offline("share", "timed out")
        viewModel.shareWith("ama@example.com")
        assertEquals(
            SharingStep.AskingEmail(isFounding = true, problem = shareErrorText(ShareException.Offline("a", "b"))),
            viewModel.settled(),
        )
    }

    @Test
    fun `skipping the address, for one's own account, still shows the invitation`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.start()
        viewModel.settled()
        viewModel.skipEmail()
        assertIs<SharingStep.ShowingCode>(viewModel.settled())
        assertTrue(calls.sharedWith.isEmpty())
    }

    @Test
    fun `sharing from the shared screen goes on to the invitation`() = runBlocking<Unit> {
        calls.shared = sharedLedger()
        val viewModel = ready()
        viewModel.askEmail()
        assertEquals(SharingStep.AskingEmail(isFounding = false), viewModel.step.value)
        viewModel.shareWith("kofi@example.com")
        assertIs<SharingStep.ShowingCode>(viewModel.settled(), "whoever it is shared with still needs the invitation")
        assertEquals("Shared with kofi@example.com. Google emails them about it.", viewModel.done.value)
    }

    @Test
    fun `skipping from the shared screen just closes`() = runBlocking<Unit> {
        calls.shared = sharedLedger()
        val viewModel = ready()
        viewModel.askEmail()
        viewModel.skipEmail()
        assertEquals(SharingStep.Idle, viewModel.step.value)
    }

    // ------------------------------------------------------------------- inviting ----

    @Test
    fun `can't scan seals the invitation into a file and shows its words`() = runBlocking<Unit> {
        calls.shared = sharedLedger()
        val viewModel = ready()
        viewModel.invite()
        viewModel.settled()
        viewModel.cantScan()
        val shown = viewModel.settled()
        assertIs<SharingStep.ShowingPassphrase>(shown)
        assertEquals(calls.sealed.passphrase, shown.passphrase)
        assertEquals(INVITATION_FILE_NAME, shown.file.name)
        assertContentEquals(calls.sealed.sealed, shown.file.readBytes())
    }

    @Test
    fun `no step that holds a secret prints it`() {
        val secrets = listOf(
            SharingStep.ShowingCode("MT1-secret-key").toString(),
            SharingStep.ShowingPassphrase("apple banana", File("x")).toString(),
            SealedInvitation(byteArrayOf(1), "apple banana").toString(),
            SharingStep.Picking("ya29.secret-token", "folder-1", listOf("a")).toString(),
            TokenResult.Granted("ya29.secret-token").toString(),
        )
        secrets.forEach { assertFalse("secret" in it || "apple" in it, "“$it” hides its secret") }
    }

    @Test
    fun `an invitation closes itself after a while`() = runBlocking<Unit> {
        calls.shared = sharedLedger()
        val viewModel = ready(shownFor = Duration.ofMillis(50))
        viewModel.invite()
        assertIs<SharingStep.ShowingCode>(viewModel.settled())
        viewModel.step.reaches { it == SharingStep.Idle }
        Unit
    }

    @Test
    fun `a refused invitation says why`() = runBlocking<Unit> {
        val viewModel = ready()
        calls.failNext = ShareException.NotShared()
        viewModel.invite()
        assertEquals(SharingStep.Idle, viewModel.settled())
        assertEquals(shareErrorText(ShareException.NotShared()), viewModel.problem.value)
    }

    // -------------------------------------------------------------------- joining ----

    @Test
    fun `a scanned code joins, signs in and opens the Picker on every slot`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.startJoin()
        assertEquals(SharingStep.ChoosingJoin, viewModel.step.value)
        viewModel.scanned("MT1-scanned")
        val picking = viewModel.settled()
        assertEquals("MT1-scanned", calls.joinedWith)
        assertIs<SharingStep.Picking>(picking)
        assertEquals("token-1", picking.token)
        assertEquals(listOf("slot-a", "slot-b"), picking.slotIds)
        assertEquals(SharingState.Shared(sharedLedger(), isPicked = false), viewModel.state.value)
    }

    @Test
    fun `a code that is not an invitation says so`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.startJoin()
        calls.failNext = ShareException.NotInvitation("bad prefix")
        viewModel.scanned("https://example.com")
        assertEquals(SharingStep.Idle, viewModel.settled())
        assertEquals(shareErrorText(ShareException.NotInvitation("x")), viewModel.problem.value)
    }

    @Test
    fun `joined but not signed in leaves the Picker for later`() = runBlocking<Unit> {
        access.answer = TokenResult.Declined
        val viewModel = ready()
        viewModel.scanned("MT1-scanned")
        assertEquals(SharingStep.Idle, viewModel.settled())
        assertEquals(SIGN_IN_DECLINED, viewModel.problem.value)
        assertEquals(SharingState.Shared(sharedLedger(), isPicked = false), viewModel.state.value)
    }

    @Test
    fun `a scanner that would not open is said`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.startJoin()
        viewModel.scanFailed(IllegalStateException("module not installed"))
        assertEquals(SharingStep.ChoosingJoin, viewModel.step.value)
        assertTrue(viewModel.problem.value!!.startsWith("The code scanner didn't open."))
        viewModel.noFilePicker()
        assertEquals(NO_FILE_PICKER, viewModel.problem.value)
    }

    @Test
    fun `an invitation file is read, then opened with the typed words`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.startJoin()
        viewModel.invitationPicked { byteArrayOf(9, 8, 7) }
        assertEquals(SharingStep.TypingPassphrase(), viewModel.settled())
        viewModel.enterPassphrase("apple banana cherry delta echo fox")
        assertIs<SharingStep.Picking>(viewModel.settled())
        val (bytes, words) = calls.joinedSealed!!
        assertContentEquals(byteArrayOf(9, 8, 7), bytes)
        assertEquals("apple banana cherry delta echo fox", words)
    }

    @Test
    fun `a file too large or unreadable is refused`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.invitationPicked { throw TooLargeForAnInvitation() }
        assertEquals(SharingStep.Idle, viewModel.settled())
        assertEquals("That file is far too large to be an invitation.", viewModel.problem.value)
        viewModel.invitationPicked { throw IOException("gone") }
        viewModel.settled()
        assertEquals("That file couldn't be read. Try again.", viewModel.problem.value)
    }

    @Test
    fun `words that cannot be the passphrase are named in the form`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.invitationPicked { byteArrayOf(1) }
        viewModel.settled()
        viewModel.enterPassphrase("   ")
        assertEquals(SharingStep.TypingPassphrase("Type the words you were told."), viewModel.step.value)
        calls.failNext = ShareException.NotPassphrase(PassphraseProblem.Unknown(2u))
        viewModel.enterPassphrase("apple bananna")
        assertEquals(SharingStep.TypingPassphrase(passphraseProblemText(PassphraseProblem.Unknown(2u))), viewModel.settled())
        calls.failNext = ShareException.WrongPassphrase()
        viewModel.enterPassphrase("apple banana cherry delta echo fig")
        assertEquals(SharingStep.TypingPassphrase(shareErrorText(ShareException.WrongPassphrase())), viewModel.settled())
        calls.failNext = ShareException.AlreadyShared()
        viewModel.enterPassphrase("apple banana cherry delta echo fox")
        assertEquals(SharingStep.TypingPassphrase(shareErrorText(ShareException.AlreadyShared())), viewModel.settled())
    }

    @Test
    fun `words with no file asks for the file again`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.enterPassphrase("apple")
        assertEquals(SharingStep.Idle, viewModel.step.value)
        assertEquals("Open the invitation file again.", viewModel.problem.value)
        assertNull(calls.joinedSealed)
    }

    @Test
    fun `cancelling forgets the file`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.invitationPicked { byteArrayOf(1) }
        viewModel.settled()
        viewModel.cancel()
        viewModel.enterPassphrase("apple")
        assertEquals("Open the invitation file again.", viewModel.problem.value)
    }

    // ------------------------------------------------------------- picking files ----

    private suspend fun picking(): SharingViewModel {
        val viewModel = ready()
        viewModel.scanned("MT1-scanned")
        assertIs<SharingStep.Picking>(viewModel.settled())
        return viewModel
    }

    @Test
    fun `every file picked is remembered for this folder and starts the first sync`() = runBlocking<Unit> {
        val viewModel = picking()
        viewModel.pickerAnswered("""{"action":"picked","ids":["slot-b","slot-a"]}""")
        assertEquals(SharingStep.Idle, viewModel.step.value)
        assertTrue(records.isPicked("folder-1"))
        assertEquals("This phone can reach the shared files. Syncing now.", viewModel.done.value)
        viewModel.state.reaches { it == SharingState.Shared(sharedLedger(), isPicked = true) }
        withTimeout(5_000) { sync.status.first { it.last != null } }
        assertEquals(1, calls.syncs)
    }

    @Test
    fun `some files picked asks for all of them`() = runBlocking<Unit> {
        val viewModel = picking()
        viewModel.pickerAnswered("""{"action":"picked","ids":["slot-a"]}""")
        assertEquals(SharingStep.TooFewPicked(1, 2), viewModel.step.value)
        assertFalse(records.isPicked("folder-1"))
        viewModel.pickFiles()
        assertIs<SharingStep.Picking>(viewModel.settled(), "open it again")
    }

    @Test
    fun `a closed Picker is none picked`() = runBlocking<Unit> {
        val viewModel = picking()
        viewModel.pickerAnswered("""{"action":"cancelled"}""")
        assertEquals(SharingStep.TooFewPicked(0, 2), viewModel.step.value)
        val again = picking()
        again.pickerClosed()
        assertEquals(SharingStep.TooFewPicked(0, 2), again.step.value)
    }

    @Test
    fun `a Picker that failed, or answered nonsense, says it didn't open`() = runBlocking<Unit> {
        val viewModel = picking()
        viewModel.pickerAnswered("""{"action":"failed","reason":"could not load Google's picker"}""")
        assertEquals(SharingStep.Idle, viewModel.step.value)
        assertEquals(PICKER_FAILED, viewModel.problem.value)
        val again = picking()
        again.pickerAnswered("{not json")
        assertEquals(PICKER_FAILED, again.problem.value)
        assertFalse(records.isPicked("folder-1"))
    }

    @Test
    fun `an answer with no Picker open is ignored`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.pickerAnswered("""{"action":"picked","ids":["slot-a","slot-b"]}""")
        assertEquals(SharingStep.Idle, viewModel.step.value)
        assertFalse(records.isPicked("folder-1"))
    }

    @Test
    fun `picking again on a phone in no shared ledger says so`() = runBlocking<Unit> {
        val viewModel = ready()
        viewModel.pickFiles()
        viewModel.settled()
        assertEquals(shareErrorText(ShareException.NotShared()), viewModel.problem.value)
    }

    // -------------------------------------------------------------------- leaving ----

    @Test
    fun `leaving asks first, then keeps the rows and forgets the shared ledger`() = runBlocking<Unit> {
        calls.shared = sharedLedger()
        records.markPicked("folder-1")
        val viewModel = ready()
        viewModel.askLeave()
        assertEquals(SharingStep.ConfirmingLeave, viewModel.step.value)
        viewModel.cancel()
        assertFalse(calls.left)
        viewModel.askLeave()
        viewModel.leave()
        assertEquals(SharingStep.Idle, viewModel.settled())
        assertTrue(calls.left)
        assertEquals(SharingState.NotShared, viewModel.state.value)
        assertFalse(records.isPicked("folder-1"))
        assertEquals("You've left the shared ledger. Everything is still on this phone.", viewModel.done.value)
    }

    @Test
    fun `a refused leave says why and stays shared`() = runBlocking<Unit> {
        calls.shared = sharedLedger()
        val viewModel = ready()
        viewModel.askLeave()
        calls.failNext = ShareException.Ledger("leave", "locked")
        viewModel.leave()
        viewModel.settled()
        assertEquals(shareErrorText(ShareException.Ledger("a", "b")), viewModel.problem.value)
        assertIs<SharingState.Shared>(viewModel.state.value)
    }

    @Test
    fun `a token Drive refused is cleared before the next ask`() = runBlocking<Unit> {
        val viewModel = ready()
        calls.failNext = ShareException.SignIn()
        viewModel.start()
        viewModel.settled()
        assertEquals(shareErrorText(ShareException.SignIn()), viewModel.problem.value)
        viewModel.start()
        assertIs<SharingStep.AskingEmail>(viewModel.settled())
        assertEquals("token-1", access.refused[1])
        assertEquals("token-2", calls.tokensUsed.first())
    }

    @Test
    fun `files out of reach offer the Picker again`() = runBlocking<Unit> {
        calls.shared = sharedLedger()
        val viewModel = ready()
        calls.failNext = ShareException.NoAccess("slot-a")
        viewModel.invite()
        viewModel.settled()
        assertTrue(viewModel.offersPickAgain.value)
        calls.failNext = ShareException.Busy()
        viewModel.invite()
        viewModel.settled()
        assertFalse(viewModel.offersPickAgain.value)
    }

    private companion object {
        const val PASSPHRASE_WORDS = 6
    }
}
