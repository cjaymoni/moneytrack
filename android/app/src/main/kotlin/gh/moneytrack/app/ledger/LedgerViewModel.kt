package gh.moneytrack.app.ledger

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.core.Ledger
import java.time.Clock
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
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

    /** A read failed. [reason] says which, for the person and for a bug report. */
    data class Failed(val reason: String) : LedgerState
}

/** The tables a ledger screen reads, and so the writes it has to re-read after. */
private val READS = setOf(ChangedTable.ACCOUNTS, ChangedTable.TRANSACTIONS, ChangedTable.CATEGORIES)

/**
 * Holds which account is open and re-reads it whenever a write it depends on commits.
 *
 * Choosing an account and a committed write both feed one conflated stream, and each read
 * runs to the end before the next starts. A read is never cancelled for a newer signal:
 * under a steady run of writes that would cancel every read and the screen would never
 * settle. A burst of signals that arrive during one read become a single read after it.
 *
 * Reads run on [reading], off the main thread: the walk crosses into Rust and formats every
 * row, which on a long ledger is too slow for a frame.
 */
class LedgerViewModel(
    private val ledger: Ledger,
    private val clock: Clock = Clock.systemDefaultZone(),
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {

    private val chosen = MutableStateFlow<String?>(null)

    private val written = ledger.touches(READS)

    val state: StateFlow<LedgerState> = combine(chosen, written) { accountId, _ -> accountId }
        .conflate()
        .map(::read)
        // Only subscribing can fail here — read() turns its own failures into state — and a
        // ledger that cannot be watched is as unreadable as one that cannot be read.
        .catch { failure -> emit(LedgerState.Failed("The ledger could not be watched for changes: ${failure.message}")) }
        .flowOn(reading)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(STOP_AFTER_MILLIS), LedgerState.Loading)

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
                mutableNotice.value = "The category was not changed. ${failure.message}"
            }
        }
    }

    /** Opens [accountId] in the ledger. An id that is no longer there falls back to the first. */
    fun choose(accountId: String) {
        chosen.value = accountId
    }

    private suspend fun read(accountId: String?): LedgerState = try {
        val accounts = ledger.accounts()
        val account = accounts.firstOrNull { it.id == accountId } ?: accounts.firstOrNull()
        if (account == null) {
            LedgerState.NoAccounts
        } else {
            val walked = ledger.walk(account)
            val balance = ledger.balance(account.id, BalanceBasis.CONFIRMED)
            val categories = ledger.categories()
            val view = ledgerView(account, walked, balance, categories, clock.instant(), clock.zone)
            LedgerState.Showing(accounts, account, categories, view)
        }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failure: Exception) {
        // Shown on the screen, so the person knows the figure is missing rather than zero.
        LedgerState.Failed("The ledger could not be read (account ${accountId ?: "default"}): ${failure.message}")
    }

    private companion object {
        /** Keeps reading through a rotation, and stops once the screen has really gone. */
        const val STOP_AFTER_MILLIS = 5_000L
    }
}
