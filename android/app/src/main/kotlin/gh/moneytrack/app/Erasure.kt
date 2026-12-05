package gh.moneytrack.app

import gh.moneytrack.app.settings.BackupViewModel
import gh.moneytrack.app.settings.SettingStore
import gh.moneytrack.app.ui.logFailure
import gh.moneytrack.core.Ledger
import java.io.File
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
 * @param forgetKey removes the ledger key from the Keystore.
 */
class Erasure(
    private val opening: Reopening<Ledger>,
    private val ledgerFile: File,
    private val scratch: File,
    private val settings: SettingStore,
    private val forgetKey: () -> Unit,
) {
    private val lock = Mutex()

    /**
     * Returns once no erase is under way. An open waits on this first, so it never makes a
     * key between the erase deleting the file and deleting the key.
     */
    suspend fun awaitQuiet() = lock.withLock { }

    /**
     * Closes the ledger and erases it.
     *
     * @throws java.io.IOException if a ledger file would not delete, or
     *   [IllegalStateException] if the key would not; either way, erasing again retries.
     */
    suspend fun run() = lock.withLock {
        opening.forget()?.let { last ->
            // An open asked for after this took the lock is still waiting on it: stop it,
            // rather than wait for something that waits for this.
            last.cancel()
            last.join()
            if (!last.isCancelled) last.await().close()
        }
        Ledger.deleteFiles(ledgerFile)
        forgetKey()
        settings.remove(BackupViewModel.LAST_BACKUP_KEY)
        // Scratch files are encrypted backups on their way somewhere: one left over is
        // space, not a leak, so it does not undo an erase that has already happened.
        if (scratch.exists() && !scratch.deleteRecursively()) {
            logFailure("remove the backup scratch folder while erasing", IllegalStateException(scratch.name))
        }
    }
}
