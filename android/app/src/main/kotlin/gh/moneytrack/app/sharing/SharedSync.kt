package gh.moneytrack.app.sharing

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.logFailure
import gh.moneytrack.app.ui.logNote
import gh.moneytrack.core.Ledger
import java.time.Duration
import java.time.Instant
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import uniffi.mt_ffi.ChangedTable
import uniffi.mt_ffi.ShareException

/** How long the ledger must go without a change on this phone before the changes are sent. */
val SYNC_AFTER_QUIET: Duration = Duration.ofSeconds(30)

/**
 * Coming back to the app within this long of a sync ending does not sync again: a turned
 * screen or a glance at another app is not worth a round trip to Drive.
 */
val FOREGROUND_GAP: Duration = Duration.ofMinutes(1)

/** Where the shared ledger's syncing stands, for the screens. */
data class SyncStatus(
    val isRunning: Boolean = false,
    /** The last sync that went through, kept across launches. */
    val last: LastSync? = null,
    /** An automatic sync found Google wants the person: show [SIGN_IN_AGAIN] with a button. */
    val needsSignIn: Boolean = false,
    /** Why the last sync did not go through, in plain words. */
    val problem: String? = null,
    /** The [problem] is one picking the shared files again may cure: offer the Picker beside it. */
    val offersPickAgain: Boolean = false,
)

/**
 * The tables whose rows the sync carries. A change touching only others (the inbox, which
 * stays on the phone that imported it) has nothing to send and starts no sync.
 */
val SYNCED_TABLES: Set<ChangedTable> = setOf(
    ChangedTable.ACCOUNTS,
    ChangedTable.CATEGORIES,
    ChangedTable.RECURRING,
    ChangedTable.TRANSACTIONS,
    ChangedTable.CATEGORY_RULES,
    ChangedTable.BUDGETS,
)

/** Whether a change to [tables] has anything to send. */
fun isSyncedChange(tables: List<ChangedTable>): Boolean = tables.any(SYNCED_TABLES::contains)

/**
 * Keeps this phone's shared ledger in step: a sync when the app comes to the front, when the
 * person asks, and [quietFor] after the last change made here. Never two at once from the app
 * (the Rust serialises them too, but a second would only wait and repeat the first).
 *
 * Only a sync the person asked for may show Google's sign-in. An automatic one that finds
 * Google wants the person stops and sets [SyncStatus.needsSignIn] instead, so a sign-in screen
 * never appears out of nowhere.
 *
 * Call everything but [sync] from one thread, the main one in the app: the pending debounce
 * is kept without a lock.
 *
 * @param revision the ledger's revision now, read as a sync ends: changes up to it are
 *   the sync's own writes, or were sent by it, and do not start another.
 */
class SharedSync(
    private val calls: SharingCalls,
    private val access: GoogleAccess,
    private val records: SharingRecords,
    private val scope: CoroutineScope,
    private val revision: () -> ULong,
    private val now: () -> Instant = Instant::now,
    private val quietFor: Duration = SYNC_AFTER_QUIET,
) {
    private val running = Mutex()

    private val mutableStatus = MutableStateFlow(SyncStatus(last = records.lastSync()))
    val status: StateFlow<SyncStatus> = mutableStatus.asStateFlow()

    /** The sync waiting for the ledger to go quiet, if any. */
    private var pending: Job? = null

    /** The newest change [pending] waits to send. */
    @Volatile
    private var newestChange: ULong = 0u

    /** A token Drive refused, to be cleared from Google's cache before asking again. */
    @Volatile
    private var refusedToken: String? = null

    /**
     * The revision as the last sync ended. A change notified at or below it was written by
     * that sync or before it; one written during a sync cannot be told from the sync's own
     * writes, so it waits for the next trigger rather than start a sync every [quietFor].
     */
    @Volatile
    private var syncedThrough: ULong = 0u

    @Volatile
    private var lastEnded: Instant? = null

    /** Syncs [quietFor] after the last of [revisions], the ledger's changes as they commit. */
    fun watch(revisions: Flow<ULong>): Job = scope.launch { revisions.collect(::changed) }

    /** A change committed at [revision]: (re)starts the wait before syncing. */
    fun changed(revision: ULong) {
        if (revision <= syncedThrough) return
        if (revision > newestChange) newestChange = revision
        pending?.cancel()
        pending = scope.launch {
            delay(quietFor.toMillis())
            pending = null
            // A sync that ended meanwhile may have covered it: its own incoming rows are changes too.
            if (newestChange <= syncedThrough) return@launch
            // Its own job, so a change landing while it runs restarts the wait, not the sync.
            scope.launch { sync(isInteractive = false) }
        }
    }

    /** The app came to the front. */
    fun foregrounded() {
        val ended = lastEnded
        if (ended != null && Duration.between(ended, now()) < FOREGROUND_GAP) return
        scope.launch { sync(isInteractive = false) }
    }

    /** The person asked for a sync, so Google may show its sign-in. */
    fun syncNow(): Job = scope.launch { sync(isInteractive = true) }

    /** Forgets the last sync and any prompt, on leaving the shared ledger. */
    fun forget() {
        pending?.cancel()
        mutableStatus.value = SyncStatus(isRunning = mutableStatus.value.isRunning)
    }

    /**
     * Syncs once, unless a sync is running already. Does nothing when this phone is in no
     * shared ledger, or has not picked its files yet: the screen asks for that.
     *
     * @return whether a sync was tried.
     */
    suspend fun sync(isInteractive: Boolean): Boolean {
        if (!running.tryLock()) return false
        mutableStatus.update { it.copy(isRunning = true) }
        try {
            syncIfReady(isInteractive)
        } finally {
            mutableStatus.update { it.copy(isRunning = false) }
            running.unlock()
        }
        return true
    }

    private suspend fun syncIfReady(isInteractive: Boolean) {
        val shared = try {
            calls.shared()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            mutableStatus.update { it.copy(problem = shareFailureText(failure, "read the shared ledger before syncing")) }
            return
        } ?: return
        if (!records.isPicked(shared.folder)) return
        val refused = refusedToken
        refusedToken = null
        val token = when (val asked = access.accessToken(isInteractive, refused)) {
            is TokenResult.Granted -> asked.token
            TokenResult.NeedsSignIn -> return mutableStatus.update { it.copy(needsSignIn = true, problem = null) }
            TokenResult.Declined -> return mutableStatus.update { it.copy(problem = SIGN_IN_DECLINED, offersPickAgain = false) }
            is TokenResult.Failed -> {
                logFailure("sign in to Google to sync", asked.cause)
                return mutableStatus.update { it.copy(problem = SIGN_IN_FAILED, offersPickAgain = false) }
            }
        }
        try {
            val report = calls.sync(token)
            // The screen names no slot or row; the log keeps them for whoever debugs a stall.
            report.blocked?.let { logNote("sync the shared ledger", "sent nothing: $it") }
            report.stalls.forEach { logNote("sync the shared ledger", "stalled: $it") }
            val last = LastSync(now(), syncReportText(report))
            // A sync whose files were forgotten while it ran is not shown as the last one.
            val isKept = records.recordSync(shared.folder, last)
            mutableStatus.update {
                it.copy(last = if (isKept) last else it.last, needsSignIn = false, problem = null, offersPickAgain = false)
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (expired: ShareException.SignIn) {
            logFailure("sync the shared ledger", expired)
            refusedToken = token
            mutableStatus.update { it.copy(needsSignIn = true, problem = null) }
        } catch (failure: Exception) {
            val said = shareFailureText(failure, "sync the shared ledger")
            val isOutOfReach = offersPickAgain(failure)
            // As on iOS: nothing syncs by itself again until the files are picked anew.
            if (isOutOfReach) records.forgetPicked()
            mutableStatus.update { it.copy(problem = said, offersPickAgain = isOutOfReach) }
        } finally {
            lastEnded = now()
            markSynced()
        }
    }

    /** Moves [syncedThrough] on. A ledger closed meanwhile has no revision; nothing more will sync on it. */
    private fun markSynced() {
        try {
            syncedThrough = revision()
        } catch (closed: IllegalStateException) {
            logFailure("read the ledger's revision after a sync", closed)
            return
        }
        // Every change the wait was for went out with this sync, or came in with it.
        if (newestChange <= syncedThrough) {
            pending?.cancel()
            pending = null
        }
    }
}

/**
 * Holds the one [SharedSync] for as long as the activity: the screens come and go, the
 * syncing goes on. [sync] is null when this build has no Google settings.
 */
class SharedSyncHolder(ledger: Ledger, access: GoogleAccess?, records: SharingRecords) : ViewModel() {
    val sync: SharedSync? = access?.let {
        SharedSync(SharingCalls.on(ledger), it, records, viewModelScope, revision = { ledger.revision })
    }

    init {
        sync?.watch(ledger.changes().filter { change -> isSyncedChange(change.tables) }.map { change -> change.revision })
    }
}
