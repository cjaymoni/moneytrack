package gh.moneytrack.app.sharing

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.NO_FILE_PICKER
import gh.moneytrack.app.ui.ScratchFolder
import gh.moneytrack.app.ui.logFailure
import gh.moneytrack.app.ui.reported
import java.io.File
import java.time.Duration
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mt_ffi.ShareException
import uniffi.mt_ffi.SharedLedgerDto

/** Whether this phone shares its ledger, as the screen shows it. */
sealed interface SharingState {
    data object Loading : SharingState

    /** This build was made without the Google settings. */
    data object NotSetUp : SharingState

    data object NotShared : SharingState

    /** In [ledger]; [isPicked] says whether this phone can reach its files yet. */
    data class Shared(val ledger: SharedLedgerDto, val isPicked: Boolean) : SharingState

    /** The shared ledger could not be read; [problem] says so. */
    data class Unreadable(val problem: String) : SharingState
}

/**
 * Where a flow on the screen is. A step that holds the ledger key, a passphrase or a token
 * keeps it out of [toString], which might reach a log.
 */
sealed interface SharingStep {
    data object Idle : SharingStep

    /** Asking whose Google account to share the folder with; [isFounding] offers to skip, for one's own account. */
    data class AskingEmail(val isFounding: Boolean, val problem: String? = null) : SharingStep

    /** The invitation as a QR code; [code] holds the ledger key in the clear. */
    class ShowingCode(val code: String) : SharingStep {
        override fun toString() = "ShowingCode(code hidden)"
    }

    /** The sealed invitation is in [file], ready to send; [passphrase] opens it. */
    class ShowingPassphrase(val passphrase: String, val file: File) : SharingStep {
        override fun toString() = "ShowingPassphrase(passphrase hidden)"
    }

    /** Choosing to scan a code or open an invitation file. */
    data object ChoosingJoin : SharingStep

    /** An invitation file is read; asking for its passphrase. */
    data class TypingPassphrase(val problem: String? = null) : SharingStep

    /** Google's Picker is open on [slotIds] of [folder]. */
    class Picking(val token: String, val folder: String, val slotIds: List<String>) : SharingStep {
        override fun toString() = "Picking(${slotIds.size} files)"
    }

    /** The Picker came back with [picked] of the [needed] files. */
    data class TooFewPicked(val picked: Int, val needed: Int) : SharingStep

    /** Asking whether to leave. */
    data object ConfirmingLeave : SharingStep
}

/** A picked invitation file, read whole, behind an interface for tests. */
fun interface PickedInvitation {
    suspend fun read(): ByteArray
}

/**
 * The Shared ledger screen: starting one, inviting, joining, picking the files, leaving.
 * Syncing itself is [sync]'s, which outlives this screen.
 *
 * The sealed invitation's bytes are held only between being read and being opened, and its
 * passphrase only in the step that shows it.
 *
 * @param access null when this build has no Google settings; the screen says so and does nothing.
 * @param passphraseWords how many words an invitation passphrase has.
 */
class SharingViewModel(
    private val calls: SharingCalls,
    private val access: GoogleAccess?,
    private val sync: SharedSync?,
    private val records: SharingRecords,
    private val scratch: File,
    val passphraseWords: Int,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val invitationShownFor: Duration = INVITATION_SHOWN_FOR,
) : ViewModel() {
    private val scratchFolder = ScratchFolder(scratch, "invitation")

    private val mutableState = MutableStateFlow<SharingState>(SharingState.Loading)
    val state: StateFlow<SharingState> = mutableState.asStateFlow()

    private val mutableStep = MutableStateFlow<SharingStep>(SharingStep.Idle)
    val step: StateFlow<SharingStep> = mutableStep.asStateFlow()

    private val mutableDone = MutableStateFlow<String?>(null)
    val done: StateFlow<String?> = mutableDone.asStateFlow()

    private val mutableProblem = MutableStateFlow<String?>(null)
    val problem: StateFlow<String?> = mutableProblem.asStateFlow()

    private val mutableOffersPickAgain = MutableStateFlow(false)

    /** The [problem] is one picking the shared files again may cure. */
    val offersPickAgain: StateFlow<Boolean> = mutableOffersPickAgain.asStateFlow()

    /** A token Drive refused, cleared from Google's cache before the next ask. */
    private var refusedToken: String? = null

    private val mutableIsBusy = MutableStateFlow(false)
    val isBusy: StateFlow<Boolean> = mutableIsBusy.asStateFlow()

    /** How syncing stands; never running when sharing is not set up. */
    val syncStatus: StateFlow<SyncStatus> = sync?.status ?: MutableStateFlow(SyncStatus()).asStateFlow()

    /** The opened invitation file's bytes, between reading it and the passphrase. */
    private var heldInvitation: ByteArray? = null

    /** Closes the invitation on screen after [invitationShownFor]. */
    private var closing: Job? = null

    // A sealed invitation is left for the share sheet, which reads it after this returns; the
    // next visit sweeps it. Sealed, it opens only with the words shown once.
    private val swept: Job = viewModelScope.launch(io) { scratchFolder.sweep() }

    init {
        refresh()
        // A sync can claim this phone's place, or find the ledger gone: show it as it ends.
        sync?.let { running ->
            viewModelScope.launch {
                running.status.map { status -> status.isRunning }.distinctUntilChanged().drop(1).filter { !it }.collect { refresh() }
            }
        }
    }

    /** Reads whether this phone shares its ledger. */
    fun refresh() {
        if (access == null) {
            mutableState.value = SharingState.NotSetUp
            return
        }
        viewModelScope.launch {
            mutableState.value = try {
                calls.shared()?.let { SharingState.Shared(it, records.isPicked(it.folder)) } ?: SharingState.NotShared
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                SharingState.Unreadable(shareFailureText(failure, "read the shared ledger"))
            }
        }
    }

    // ------------------------------------------------------------------- starting ----

    /** Signs in, makes the shared ledger in the person's Drive, then asks who to share it with. */
    fun start() = work("found a shared ledger") {
        val shared = withToken { token -> calls.found(token) } ?: return@work
        // This phone made the files, so it reaches them without the Picker.
        records.markPicked(shared.folder)
        mutableState.value = SharingState.Shared(shared, isPicked = true)
        sync?.syncNow()
        mutableStep.value = SharingStep.AskingEmail(isFounding = true)
    }

    /** Asks whose Google account to share the folder with, from the shared screen. */
    fun askEmail() {
        if (mutableIsBusy.value) return
        endFlow()
        clearMessages()
        mutableStep.value = SharingStep.AskingEmail(isFounding = false)
    }

    /** Shares the folder with the Google account at [email]. */
    fun shareWith(email: String) {
        val asking = mutableStep.value as? SharingStep.AskingEmail ?: return
        val refused = emailProblem(email)
        if (refused != null) {
            mutableStep.value = asking.copy(problem = refused)
            return
        }
        val onFailure = { said: String -> mutableStep.value = asking.copy(problem = said) }
        work("share the shared ledger", onFailure) {
            withToken { token -> calls.share(token, email.trim()) } ?: return@work
            // Whoever the folder is shared with still needs the key, so the invitation follows.
            mutableDone.value = "Shared with ${email.trim()}. Google emails them about it."
            showCode()
        }
    }

    /** Goes on without sharing the folder: the other device signs in to the same Google account. */
    fun skipEmail() {
        val asking = mutableStep.value as? SharingStep.AskingEmail ?: return
        if (asking.isFounding) work("write the invitation") { showCode() } else cancel()
    }

    // ------------------------------------------------------------------- inviting ----

    /** Shows the invitation as a QR code. */
    fun invite() = work("write the invitation") { showCode() }

    /** Seals the invitation for sending as a file, and shows the words that open it. */
    fun cantScan() = work("seal the invitation") {
        val sealed = calls.sealInvitation()
        swept.join()
        // Under its own name, which the person receiving it sees; a second invitation replaces the first.
        val file = withContext(io) {
            check(scratch.isDirectory || scratch.mkdirs()) { "could not make the invitation scratch folder" }
            scratch.resolve(INVITATION_FILE_NAME).also { it.writeBytes(sealed.sealed) }
        }
        show(SharingStep.ShowingPassphrase(sealed.passphrase, file))
    }

    /** The person is done with the invitation on screen. */
    fun closeInvitation() = cancel()

    /** The share sheet would not open. */
    fun noShareSheet() {
        mutableProblem.value = "This phone has no app to send the file with. Use the QR code instead."
    }

    private suspend fun showCode() = show(SharingStep.ShowingCode(calls.invitationCode()))

    private fun show(invitation: SharingStep) {
        mutableStep.value = invitation
        closing?.cancel()
        closing = viewModelScope.launch {
            delay(invitationShownFor.toMillis())
            if (mutableStep.value === invitation) mutableStep.value = SharingStep.Idle
        }
    }

    // -------------------------------------------------------------------- joining ----

    fun startJoin() {
        if (mutableIsBusy.value) return
        endFlow()
        clearMessages()
        mutableStep.value = SharingStep.ChoosingJoin
    }

    /** Joins with the invitation code the scanner read. */
    fun scanned(code: String) = work("join a shared ledger from a code") { joined(calls.join(code)) }

    /** The system open dialog could not be opened. */
    fun noFilePicker() {
        mutableProblem.value = NO_FILE_PICKER
    }

    /** The code scanner would not open or failed part way. */
    fun scanFailed(failure: Exception) {
        mutableProblem.value = reported(
            "The code scanner didn't open. Try again in a minute, or use an invitation file instead.",
            "scan an invitation code",
            failure,
        )
    }

    /** Reads the picked invitation file, then asks for its passphrase. */
    fun invitationPicked(file: PickedInvitation) = work("read an invitation file", sentence = ::fileProblem) {
        heldInvitation = withContext(io) { file.read() }
        mutableStep.value = SharingStep.TypingPassphrase()
    }

    /** Opens the held invitation with [passphrase] and joins. */
    fun enterPassphrase(passphrase: String) {
        val sealed = heldInvitation
        if (sealed == null) {
            endFlow()
            mutableProblem.value = "Open the invitation file again."
            return
        }
        if (passphrase.isBlank()) {
            mutableStep.value = SharingStep.TypingPassphrase("Type the words you were told.")
            return
        }
        val onFailure = { said: String -> mutableStep.value = SharingStep.TypingPassphrase(said) }
        work("join a shared ledger from a file", onFailure) {
            try {
                joined(calls.joinSealed(sealed, passphrase))
            } catch (refused: ShareException.NotPassphrase) {
                mutableStep.value = SharingStep.TypingPassphrase(passphraseProblemText(refused.problem))
            } catch (refused: ShareException.WrongPassphrase) {
                mutableStep.value = SharingStep.TypingPassphrase(shareErrorText(refused))
            }
        }
    }

    /** Joined [shared]: signs in and opens the Picker on its files. */
    private suspend fun joined(shared: SharedLedgerDto) {
        heldInvitation = null
        mutableState.value = SharingState.Shared(shared, records.isPicked(shared.folder))
        mutableStep.value = SharingStep.Idle
        mutableDone.value = "You've joined the shared ledger."
        openPicker(shared)
    }

    // ------------------------------------------------------------- picking files ----

    /** Opens Google's Picker on the shared ledger's files, again. */
    fun pickFiles() = work("open Google's Picker") {
        val shared = calls.shared() ?: throw ShareException.NotShared()
        openPicker(shared)
    }

    private suspend fun openPicker(shared: SharedLedgerDto) {
        val token = signedIn() ?: return
        mutableStep.value = SharingStep.Picking(token, shared.folder, shared.slotIds)
    }

    /** The Picker page's answer, as it posted it. */
    fun pickerAnswered(text: String) {
        val picking = mutableStep.value as? SharingStep.Picking ?: return
        when (val outcome = pickOutcome(pickerAnswer(text), picking.slotIds)) {
            PickOutcome.All -> {
                records.markPicked(picking.folder)
                endFlow()
                mutableDone.value = "This phone can reach the shared files. Syncing now."
                refresh()
                sync?.syncNow()
            }
            is PickOutcome.TooFew -> mutableStep.value = SharingStep.TooFewPicked(outcome.picked, outcome.needed)
            is PickOutcome.Failed -> {
                logFailure("open Google's Picker", IllegalStateException(outcome.reason))
                endFlow()
                mutableProblem.value = PICKER_FAILED
            }
        }
    }

    /** The person closed the Picker screen without an answer. */
    fun pickerClosed() {
        val picking = mutableStep.value as? SharingStep.Picking ?: return
        mutableStep.value = SharingStep.TooFewPicked(0, picking.slotIds.toSet().size)
    }

    // -------------------------------------------------------------------- syncing ----

    /** Syncs now, signing in to Google if it asks. */
    fun syncNow() {
        clearMessages()
        sync?.syncNow()
    }

    // -------------------------------------------------------------------- leaving ----

    fun askLeave() {
        if (mutableIsBusy.value) return
        endFlow()
        clearMessages()
        mutableStep.value = SharingStep.ConfirmingLeave
    }

    /** Leaves the shared ledger; the rows stay here. */
    fun leave() = work("leave the shared ledger") {
        calls.leave()
        records.forget()
        sync?.forget()
        mutableState.value = SharingState.NotShared
        endFlow()
        mutableDone.value = "You've left the shared ledger. Everything is still on this phone."
    }

    /** Stops the flow under way. */
    fun cancel() {
        if (mutableIsBusy.value) return
        endFlow()
    }

    // ------------------------------------------------------------------- plumbing ----

    /** A token from Google, asking the person if need be, or null with the reason shown. */
    /**
     * Runs [call] with a token from Google, or returns null with the reason shown. A token
     * Drive refuses is remembered, so the next ask clears it from Google's cache.
     */
    private suspend fun <T> withToken(call: suspend (String) -> T): T? {
        val token = signedIn() ?: return null
        try {
            return call(token)
        } catch (expired: ShareException.SignIn) {
            refusedToken = token
            throw expired
        }
    }

    private suspend fun signedIn(): String? {
        val refused = refusedToken
        refusedToken = null
        val asked = access?.accessToken(isInteractive = true, refusedToken = refused) ?: return null
        return when (asked) {
            is TokenResult.Granted -> asked.token
            // Asked interactively, Google should not answer this; treated as not finished.
            TokenResult.NeedsSignIn, TokenResult.Declined -> null.also { mutableProblem.value = SIGN_IN_DECLINED }
            is TokenResult.Failed -> null.also { mutableProblem.value = reported(SIGN_IN_FAILED, "sign in to Google", asked.cause) }
        }
    }

    /**
     * Runs one step of a flow, holding every other until it ends. A failure is said by
     * [onFailure]: by default the flow ends and the screen shows why.
     */
    private fun work(
        operation: String,
        onFailure: ((String) -> Unit)? = null,
        sentence: (Exception) -> String = { shareFailureText(it, operation) },
        step: suspend () -> Unit,
    ) {
        if (access == null || mutableIsBusy.value) return
        mutableIsBusy.value = true
        clearMessages()
        viewModelScope.launch {
            try {
                step()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                val said = sentence(failure)
                if (onFailure != null) {
                    onFailure(said)
                } else {
                    endFlow()
                    mutableProblem.value = said
                    mutableOffersPickAgain.value = offersPickAgain(failure)
                }
            } finally {
                mutableIsBusy.value = false
            }
        }
    }

    private fun fileProblem(failure: Exception): String = reported(
        if (failure is TooLargeForAnInvitation) "That file is far too large to be an invitation." else "That file couldn't be read. Try again.",
        "read an invitation file",
        failure,
    )

    private fun endFlow() {
        heldInvitation = null
        closing?.cancel()
        closing = null
        mutableStep.value = SharingStep.Idle
    }

    private fun clearMessages() {
        mutableOffersPickAgain.value = false
        mutableDone.value = null
        mutableProblem.value = null
    }
}
