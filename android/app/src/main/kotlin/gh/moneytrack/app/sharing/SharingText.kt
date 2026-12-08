package gh.moneytrack.app.sharing

import gh.moneytrack.app.ui.longDate
import gh.moneytrack.app.ui.reported
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.PassphraseProblem
import uniffi.mt_ffi.PushBlocked
import uniffi.mt_ffi.ShareException
import uniffi.mt_ffi.SharedLedgerDto
import uniffi.mt_ffi.SyncReportDto
import uniffi.mt_ffi.SyncStall

/** Said in place of the screen when this build was made without the Google settings. */
const val SHARING_NOT_SET_UP = "Sharing isn't set up in this build."

/** Said wherever an automatic sync found Google wants the person to sign in again. */
const val SIGN_IN_AGAIN = "Sign in to Google again to keep sharing."

/** Said when the person closed Google's sign-in. */
const val SIGN_IN_DECLINED = "Sharing needs you to sign in to Google. Try again when you're ready."

/** Said when Google could not be asked for a sign-in at all. */
const val SIGN_IN_FAILED = "Couldn't sign in to Google. Check your connection, then try again."

/** Said with every passphrase shown, because sending it with the file defeats it. */
const val PASSPHRASE_IN_PERSON =
    "Tell them these words in person or on a call. Never send them with the file: anyone with both can open your shared ledger."

/** Said before joining, because everything on this phone goes to the shared ledger. */
const val JOINING_SHARES_EVERYTHING =
    "Everything already on this phone will be shared with everyone in the shared ledger."

/** Said before leaving. */
const val LEAVING_KEEPS_EVERYTHING =
    "Everything stays on this phone, and nothing in Google Drive changes. This phone stops sending and receiving changes."

/** Said when the Picker answered with fewer than every slot. */
const val PICK_EVERY_FILE =
    "Moneytrack needs every one of the shared ledger's files to sync. Open the picker again and select all of them."

/** Said when the Picker page could not show Google's Picker. */
const val PICKER_FAILED = "Google Drive's file picker didn't open. Check your connection, then try again."

private const val TRY_AGAIN = "That didn't work. Try again."

/**
 * What to tell the person when a shared-ledger call fails: what happened and what to do. The
 * detail, which can name Drive files, is logged with [operation]; tokens, invitation codes
 * and passphrases never reach an exception, so never reach the log.
 */
fun shareFailureText(failure: Exception, operation: String): String =
    reported(if (failure is ShareException) shareErrorText(failure) else TRY_AGAIN, operation, failure)

/** One sentence for each way a shared-ledger call refuses. */
fun shareErrorText(failure: ShareException): String = when (failure) {
    is ShareException.SignIn -> "Google didn't accept the sign-in. Sign in to Google again, then try again."
    is ShareException.NoAccess ->
        "This Google account can't open the shared files. Pick them again, or ask whoever shared them to check the folder is still shared with you."
    is ShareException.Missing ->
        "This Google account can't find the shared files. Pick them again, or ask whoever shared them to check the folder is still shared with you."
    is ShareException.Busy -> "Google Drive is busy. Try again in a few minutes."
    is ShareException.DriveFull ->
        "The Google Drive holding the shared ledger is full. Its owner needs to free up space, then sync again."
    is ShareException.Offline -> "Couldn't reach Google Drive. Check your connection, then try again."
    is ShareException.Drive -> "Google Drive answered in a way Moneytrack didn't expect. Try again later."
    is ShareException.SlotTooLarge ->
        "A file in the shared folder is too large to read, so syncing has stopped. The device that wrote it needs an updated Moneytrack."
    is ShareException.Full -> "Every place in this shared ledger is taken by other devices, so this phone can't send its changes."
    is ShareException.WrongKey ->
        "The shared files don't open with this invitation. Ask for a new invitation, or update Moneytrack if the others have a newer one."
    is ShareException.NotShared -> "This phone isn't in a shared ledger any more."
    is ShareException.AlreadyShared -> "This phone is already in a shared ledger. Leave it first."
    is ShareException.NotInvitation -> "That isn't a Moneytrack invitation, or it's damaged. Ask for a new one."
    is ShareException.InvitationTooNew -> "That invitation was made by a newer Moneytrack. Update the app, then try again."
    is ShareException.NotPassphrase -> passphraseProblemText(failure.problem)
    is ShareException.WrongPassphrase ->
        "Those words don't open this invitation. Check each one, or ask for a new invitation."
    // Changes a sync applied before failing stay applied, so this claims nothing was undone.
    is ShareException.Ledger -> "Something went wrong with the ledger on this phone. Anything that already arrived stays. Try again."
    is ShareException.Failed -> TRY_AGAIN
}

/**
 * Whether [failure] is one picking the shared files again may cure: the files are out of this
 * account's reach. A slot too large to read is not: the account reached it.
 */
fun offersPickAgain(failure: Exception): Boolean =
    failure is ShareException.NoAccess || failure is ShareException.Missing

/** Said beside a disabled "Sync now" until this phone can reach the shared files. */
const val PICK_FILES_FIRST = "Pick the shared files first."

/** Said while leaving or restoring waits for a running sync, which holds the ledger until it ends. */
const val WAITING_FOR_SYNC = "Waiting for a sync to finish…"

/** What a busy leave or restore says: [WAITING_FOR_SYNC] while a sync holds the ledger, else nothing. */
fun waitingText(isBusy: Boolean, isSyncRunning: Boolean): String? = if (isBusy && isSyncRunning) WAITING_FOR_SYNC else null

/** Why typed words cannot be an invitation passphrase. */
fun passphraseProblemText(problem: PassphraseProblem): String = when (problem) {
    is PassphraseProblem.Count -> "The passphrase has ${problem.expected} words. You've typed ${problem.words}."
    is PassphraseProblem.Unknown -> "Word ${problem.position} isn't one Moneytrack uses. Check its spelling."
    PassphraseProblem.TooLong -> "That's longer than any passphrase."
}

/**
 * How many words [typed] holds, as the person sees them: split on spaces, with a full stop or
 * comma after a word not counting as one.
 */
fun typedWords(typed: String): Int =
    typed.split(WHITESPACE).count { word -> word.trim(*IGNORED_PUNCTUATION).isNotEmpty() }

/** Said under the passphrase field as it is typed: progress, or too many words. */
fun passphraseTypingText(typed: String, expected: Int): String {
    val words = typedWords(typed)
    return if (words > expected) {
        "That's $words words. The passphrase has $expected."
    } else {
        "$words of $expected words"
    }
}

/** Whether the field holds too many words, so the hint shows as a problem. */
fun isTooManyWords(typed: String, expected: Int): Boolean = typedWords(typed) > expected

private val WHITESPACE = Regex("""\s+""")
private val IGNORED_PUNCTUATION = charArrayOf('.', ',')

/**
 * Why [email] cannot be a Google account's address, or null if it might be. Only the shape is
 * checked; Google is the judge of the rest.
 */
fun emailProblem(email: String): String? {
    val trimmed = email.trim()
    return when {
        trimmed.isEmpty() -> "Enter their Google account's email address."
        !EMAIL_SHAPE.matches(trimmed) -> "That doesn't look like an email address."
        else -> null
    }
}

private val EMAIL_SHAPE = Regex("""[^\s@]+@[^\s@]+\.[^\s@]+""")

/** One sentence for each thing a sync did, in the order a person cares about. */
fun syncReportText(report: SyncReportDto): List<String> {
    val said = mutableListOf<String>()
    report.blocked?.let { said += blockedText(it) }
    if (report.pushed > 0u) said += "Sent ${changes(report.pushed)}."
    if (report.received > 0u) said += "Received ${changes(report.received)}."
    if (report.overwritten > 0u) {
        val count = report.overwritten
        said += if (count == 1u) {
            "1 of your unsent changes was replaced by a newer one from another device."
        } else {
            "$count of your unsent changes were replaced by newer ones from another device."
        }
    }
    if (report.restarted) said += "This phone sent everything it has again, as it does the first time."
    report.stalls.mapTo(said, ::stallText)
    if (said.isEmpty()) said += "Everything was already up to date."
    return said
}

/** Why this phone sent nothing. */
fun blockedText(blocked: PushBlocked): String = when (blocked) {
    is PushBlocked.SlotTaken ->
        "This phone sent nothing: another device is using its place in the shared ledger, and every other place is taken."
    is PushBlocked.Unreadable ->
        "This phone sent nothing: its file in Google Drive can't be read, so it was left alone in case another device needs it."
    is PushBlocked.TooLarge ->
        "This phone sent nothing: what it has sent no longer fits in its file in Google Drive. It still receives changes."
}

/** One device's changes that did not all arrive, in one sentence. Slot ids mean nothing to a person, so none is named. */
fun stallText(stall: SyncStall): String = when (stall) {
    is SyncStall.Waiting ->
        "Some changes from another device are waiting for a row that hasn't arrived yet. They'll be tried again next sync."
    is SyncStall.Conflict ->
        "Some changes from another device clash with what's on this phone, so they weren't applied."
    is SyncStall.Rejected -> "Some changes from another device weren't valid, so they weren't applied."
    is SyncStall.Unreadable -> "Another device's file in Google Drive couldn't be read. It'll be tried again next sync."
    is SyncStall.TooNew -> "Another device runs a newer Moneytrack. Update the app to get its changes."
    is SyncStall.Forged -> "A file in the shared folder doesn't open with this ledger's key, so it was ignored."
    is SyncStall.Clash ->
        "Another device's file says this phone wrote it. If this app's data was copied to another phone, leave the shared ledger on one of them."
    is SyncStall.Rewound ->
        "An older copy of another device's file was put back. Its changes resume once that device syncs again."
    is SyncStall.TooLarge -> "Another device's file is too large to read. That device needs an updated Moneytrack."
}

/** "Last synced Monday 7 December 2026 at 14:05." or that it has not synced yet. */
fun lastSyncText(last: LastSync?, zone: ZoneId): String =
    if (last == null) "Not synced yet." else "Last synced ${longDate(last.at, zone)} at ${CLOCK.format(last.at.atZone(zone))}."

private val CLOCK = DateTimeFormatter.ofPattern("HH:mm", Locale.UK)

/** How many devices can share [shared], and whether this phone has its place yet. */
fun sharedLedgerText(shared: SharedLedgerDto): List<String> = listOf(
    "Up to ${shared.slots} devices can share this ledger.",
    if (shared.ownSlot == null) {
        "This phone takes its place in the shared ledger at its first sync."
    } else {
        "This phone has its place in the shared ledger."
    },
)

private fun changes(count: UInt) = if (count == 1u) "1 change" else "$count changes"
