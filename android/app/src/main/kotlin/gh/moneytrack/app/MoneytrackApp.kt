package gh.moneytrack.app

import gh.moneytrack.app.settings.AppearanceSetting
import gh.moneytrack.app.settings.BACKUP_SCRATCH
import gh.moneytrack.app.settings.GoogleSettings
import gh.moneytrack.app.settings.PreferencesStore
import gh.moneytrack.app.settings.SettingStore
import gh.moneytrack.app.sharing.INVITATION_SCRATCH
import gh.moneytrack.app.sharing.PlayGoogleAccess
import gh.moneytrack.app.sharing.forgetPickerSession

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
import kotlinx.coroutines.withContext
import kotlinx.coroutines.flow.StateFlow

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

    /** Google's sign-in for the shared ledger, or null when this build was made without its settings. */
    val googleAccess: PlayGoogleAccess? by lazy { GoogleSettings.ofBuild()?.let { PlayGoogleAccess(this) } }

    /** Light, dark or following the phone, as chosen in Settings. */
    val appearance: AppearanceSetting by lazy { AppearanceSetting(settings) }

    /**
     * Erases the ledger, its key and its backup history, in the background so leaving the
     * screen cannot stop it half way. How it went is in [erasures] and [eraseProblem].
     */
    fun erase(): Deferred<Unit> = scope.async { erasure.eraseAndSay() }

    /** How many erases have ended; an activity started before the latest starts afresh. */
    val erasures: StateFlow<Int> get() = erasure.finished

    /** What to say about an erase that stopped part way, until [dismissEraseProblem]. */
    val eraseProblem: StateFlow<String?> get() = erasure.problem

    fun dismissEraseProblem() = erasure.dismissProblem()

    private val opening: Reopening<Ledger> = Reopening(scope) { erasure.whileQuiet { openLedger() } }

    /**
     * Opens the ledger and brings it up to date. A ledger whose starting categories cannot
     * be written, or an open stopped part way, is closed again: nothing will use it.
     */
    private suspend fun openLedger(): Ledger {
        val ledger = Ledger.open(filesDir.resolve(LEDGER_FILE), LedgerKey.fromKeystore(this))
        // Shut, not just closed: a call still running would otherwise keep the file open
        // past the lock, where an erase could delete it.
        cleaningUpOnFailure(cleanup = ledger::shut) {
            // Idempotent, so it runs on every open: a fresh ledger gets the starting
            // categories, and one that has ever had any is left as the person keeps it.
            ledger.seedCategories()
            topUp(ledger)
        }
        return ledger
    }

    /**
     * Writes the next stretch of planned rows for any series that has fallen behind while
     * the app was closed; most days it writes nothing. A series that will not top up must
     * not lock anyone out of their ledger: the rows already written stand, and the next open
     * tries again.
     */
    private suspend fun topUp(ledger: Ledger) {
        try {
            ledger.topUp(LocalDate.now()).failed.forEach { failure ->
                logFailure("top up a repeating series on opening", IllegalStateException(failure))
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            logFailure("top up the repeating series on opening", failure)
        }
    }

    private val erasure by lazy {
        Erasure(
            opening,
            filesDir.resolve(LEDGER_FILE),
            listOf(cacheDir.resolve(BACKUP_SCRATCH), cacheDir.resolve(INVITATION_SCRATCH)),
            settings,
            forgetGoogle = ::forgetGoogle,
        ) { LedgerKey.forget(this) }
    }

    /** Signs the app out of Google here and clears the Picker's web session, both on the main thread. */
    private suspend fun forgetGoogle() {
        googleAccess?.signOut()
        withContext(Dispatchers.Main) { forgetPickerSession() }
    }

    private companion object {
        const val LEDGER_FILE = "ledger.db"
        const val SETTINGS_FILE = "settings"
    }
}
