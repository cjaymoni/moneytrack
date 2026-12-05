package gh.moneytrack.app

import gh.moneytrack.app.settings.AppearanceSetting
import gh.moneytrack.app.settings.BACKUP_SCRATCH
import gh.moneytrack.app.settings.PreferencesStore
import gh.moneytrack.app.settings.SettingStore

import android.app.Application
import gh.moneytrack.app.ui.logFailure
import gh.moneytrack.core.Ledger
import gh.moneytrack.core.LedgerKey
import java.time.LocalDate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async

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

    /** The app's own preferences file: the appearance, when the last backup was saved. */
    val settings: SettingStore by lazy { PreferencesStore(getSharedPreferences(SETTINGS_FILE, MODE_PRIVATE)) }

    /** Light, dark or following the phone, as chosen in Settings. */
    val appearance: AppearanceSetting by lazy { AppearanceSetting(settings) }

    /** Erases the ledger, its key and its backup history, in the background; await it before restarting. */
    fun erase(): Deferred<Unit> = scope.async { erasure.run() }

    private val opening: Reopening<Ledger> = Reopening(scope) {
        erasure.awaitQuiet()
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
        // Writes the next stretch of planned rows for any series that has fallen behind
        // while the app was closed; most days it writes nothing. A series that will not top
        // up must not lock anyone out of their ledger: the rows already written stand, and
        // the next open tries again.
        try {
            ledger.topUp(LocalDate.now()).failed.forEach { failure ->
                logFailure("top up a repeating series on opening", IllegalStateException(failure))
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            logFailure("top up the repeating series on opening", failure)
        }
        ledger
    }

    private val erasure by lazy {
        Erasure(opening, filesDir.resolve(LEDGER_FILE), cacheDir.resolve(BACKUP_SCRATCH), settings) { LedgerKey.forget(this) }
    }

    private companion object {
        const val LEDGER_FILE = "ledger.db"
        const val SETTINGS_FILE = "settings"
    }
}
