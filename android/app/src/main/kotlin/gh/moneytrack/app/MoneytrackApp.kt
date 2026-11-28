package gh.moneytrack.app

import android.app.Application
import gh.moneytrack.core.Ledger
import gh.moneytrack.core.LedgerKey
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/**
 * The process, and the one open ledger it holds.
 *
 * The ledger is opened here rather than in an activity so a rotation or a recreated
 * activity reuses the connection instead of opening the encrypted file a second time
 * while the first is still held.
 */
class MoneytrackApp : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /**
     * The ledger, opening in the background from first use. Reading the key touches the
     * Keystore and opening runs the migrations, so neither happens on the main thread. A
     * ledger whose starting categories cannot be written does not open: the failure is
     * shown rather than leaving an entry screen with nothing to pick. Asking again after a
     * failure tries again.
     */
    fun ledger(): Deferred<Ledger> = opening.current()

    private val opening = Reopening(scope) {
        val ledger = Ledger.open(filesDir.resolve(LEDGER_FILE), LedgerKey.fromKeystore(this@MoneytrackApp))
        // Idempotent, so it runs on every open: a fresh ledger gets the starting
        // categories, and one that has ever had any is left as the person keeps it.
        try {
            ledger.seedCategories()
        } catch (failure: Exception) {
            // The open is refused, so nothing will ever use this ledger: let the file go.
            ledger.close()
            throw failure
        }
        ledger
    }

    private companion object {
        const val LEDGER_FILE = "ledger.db"
    }
}
