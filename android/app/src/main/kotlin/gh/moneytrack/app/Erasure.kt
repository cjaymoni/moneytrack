package gh.moneytrack.app

import gh.moneytrack.app.settings.BackupViewModel
import gh.moneytrack.app.settings.SettingStore
import gh.moneytrack.app.sharing.SharingRecords
import gh.moneytrack.app.ui.logFailure
import gh.moneytrack.app.ui.reported
import gh.moneytrack.core.Ledger
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Erasing everything on the phone: the ledger, its key, and what only made sense with them.
 * The appearance setting stays; it belongs to the phone, not to the money.
 *
 * The file goes before the key. Were the process to die between the two, the next open
 * would find the old key and no file, and start an empty ledger, which is what was asked
 * for. The other order would leave a file nothing can open, and a screen saying so on
 * every launch. Forgetting the key afterwards is what makes the erase hold: whatever the
 * flash still keeps of the old file cannot be read without it.
 *
 * @param opening the app's ledger, opened on first use; the next use after this opens afresh.
 * @param scratches the cache folders where files wait for a system dialog: backups, invitations.
 * @param forgetGoogle signs the app out of Google on this phone and clears the Picker's web
 *   session. Logs its own failures: once the ledger is gone, the erase has happened.
 * @param forgetKey removes the ledger key from the Keystore.
 */
class Erasure(
    private val opening: Reopening<Ledger>,
    private val ledgerFile: File,
    private val scratches: List<File>,
    private val settings: SettingStore,
    private val forgetGoogle: suspend () -> Unit,
    private val forgetKey: () -> Unit,
) {
    private val lock = Mutex()

    private val mutableFinished = MutableStateFlow(0)

    /**
     * How many erases have ended, whether or not they finished the job. Each one closed the
     * ledger, so a screen opened before the latest holds a closed one and must start afresh.
     */
    val finished: StateFlow<Int> = mutableFinished.asStateFlow()

    private val mutableProblem = MutableStateFlow<String?>(null)

    /** What to tell the person about the last erase if it stopped part way, until dismissed. */
    val problem: StateFlow<String?> = mutableProblem.asStateFlow()

    /** Erases, then records how it went in [problem] and [finished]. Never throws but to cancel. */
    suspend fun eraseAndSay() {
        try {
            mutableProblem.value = eraseOrSay(::run)
        } finally {
            mutableFinished.update { it + 1 }
        }
    }

    fun dismissProblem() {
        mutableProblem.value = null
    }

    /**
     * Runs [open] with no erase under way, and keeps any from starting until it ends. So an
     * open never makes a key between an erase deleting the file and deleting the key, and an
     * erase never deletes a file an open is still making.
     */
    suspend fun <T> whileQuiet(open: suspend () -> T): T = lock.withLock { open() }

    /**
     * Closes the ledger and erases it.
     *
     * @throws java.io.IOException if a ledger file would not delete, or
     *   [IllegalStateException] if the key would not; either way, erasing again retries.
     */
    suspend fun run() = lock.withLock {
        opening.forget()?.let { last ->
            // With the lock held here, an open has either finished or not begun: one still
            // waiting for the lock is stopped before it opens anything. A finished one is
            // shut, which waits for any call still running on it.
            last.cancel()
            last.join()
            if (!last.isCancelled) last.await().shut()
        }
        Ledger.deleteFiles(ledgerFile)
        forgetKey()
        settings.remove(BackupViewModel.LAST_BACKUP_KEY)
        // The shared ledger went with the file; what was kept about it goes too.
        SharingRecords(settings).forget()
        forgetGoogle()
        // Scratch files are encrypted backups and sealed invitations on their way somewhere:
        // one left over is space, not a leak, so it does not undo an erase that has happened.
        for (scratch in scratches) {
            if (scratch.exists() && !scratch.deleteRecursively()) {
                logFailure("remove a scratch folder while erasing", IllegalStateException(scratch.name))
            }
        }
    }
}

/** Said when the erase stopped part way. */
const val ERASE_FAILED = "Not everything was erased. Try again."

/**
 * Runs [erase], and returns what to tell the person if it failed, or null if it finished.
 * The detail of a failure goes to the log.
 */
suspend fun eraseOrSay(erase: suspend () -> Unit): String? = try {
    erase()
    null
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (failure: Exception) {
    reported(ERASE_FAILED, "erase everything", failure)
}
