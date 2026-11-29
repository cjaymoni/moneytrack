package gh.moneytrack.app.ledger

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.LiveRead
import gh.moneytrack.app.ui.reported
import gh.moneytrack.core.Ledger
import java.time.Clock
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.BalanceBasis
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.ChangedTable

/** What the ledger screen can be showing. */
sealed interface LedgerState {
    data object Loading : LedgerState

    /** The ledger is open and holds no account yet: the first thing to do is open one. */
    data object NoAccounts : LedgerState

    data class Showing(
        val accounts: List<AccountDto>,
        val account: AccountDto,
        val categories: List<CategoryDto>,
        val view: LedgerView,
    ) : LedgerState

    /** A read failed. [reason] is for the person; the detail went to the log. */
    data class Failed(val reason: String) : LedgerState
}

/** The tables a ledger screen reads, and so the writes it has to re-read after. */
private val READS = setOf(ChangedTable.ACCOUNTS, ChangedTable.TRANSACTIONS, ChangedTable.CATEGORIES)

/** What the screen says when the ledger cannot be read or watched. */
const val LEDGER_UNREADABLE = "The ledger could not be read just now. Nothing in it has changed."

/**
 * Holds which account is open and re-reads it whenever a write it depends on commits.
 *
 * The reading itself — off the main thread, never cancelled mid-read, retried on request —
 * is [LiveRead]'s.
 */
class LedgerViewModel(
    private val ledger: Ledger,
    private val clock: Clock = Clock.systemDefaultZone(),
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {

    private val chosen = MutableStateFlow<String?>(null)

    private val live = LiveRead(
        scope = viewModelScope,
        ledger = ledger,
        tables = READS,
        inputs = chosen,
        initial = LedgerState.Loading,
        reading = reading,
        read = ::read,
        unreadable = { accountId, failure ->
            // Shown on the screen, so the person knows the figure is missing rather than zero.
            LedgerState.Failed(reported(LEDGER_UNREADABLE, "read the ledger${accountId?.let { " for account $it" }.orEmpty()}", failure))
        },
    )

    val state: StateFlow<LedgerState> = live.state

    private val mutableNotice = MutableStateFlow<String?>(null)

    /** Something the person should be told once, such as a refiling that did not save. */
    val notice: StateFlow<String?> = mutableNotice.asStateFlow()

    /** The [notice] has been shown. */
    fun noticeShown() {
        mutableNotice.value = null
    }

    /**
     * Files a row under [categoryId], or under none. The ledger re-reads itself when the
     * write commits, so nothing here touches the state; a failure becomes a [notice].
     */
    fun refile(transactionId: String, categoryId: String?) {
        viewModelScope.launch {
            try {
                ledger.setCategory(transactionId, categoryId)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableNotice.value = reported(
                    "The category was not changed. Try again.",
                    "refile transaction $transactionId under ${categoryId ?: "no category"}",
                    failure,
                )
            }
        }
    }

    /**
     * Marks a planned row as paid or received. Like [refile], the ledger re-reads itself
     * when the write commits; a failure becomes a [notice].
     */
    fun markHappened(transactionId: String) {
        viewModelScope.launch {
            try {
                ledger.markHappened(transactionId)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableNotice.value = reported("That was not marked as happened. Try again.", "mark transaction $transactionId as happened", failure)
            }
        }
    }

    /** Tries again after a failure: subscribes afresh and reads. */
    fun retry() = live.retry()

    /** Opens [accountId] in the ledger. An id that is no longer there falls back to the first. */
    fun choose(accountId: String) {
        chosen.value = accountId
    }

    private suspend fun read(accountId: String?): LedgerState {
        val accounts = ledger.accounts()
        val account = accounts.firstOrNull { it.id == accountId } ?: accounts.firstOrNull()
            ?: return LedgerState.NoAccounts
        val walked = ledger.walk(account)
        val balance = ledger.balance(account.id, BalanceBasis.CONFIRMED)
        val categories = ledger.categories()
        val view = ledgerView(account, walked, balance, categories, clock.instant(), clock.zone)
        return LedgerState.Showing(accounts, account, categories, view)
    }
}
