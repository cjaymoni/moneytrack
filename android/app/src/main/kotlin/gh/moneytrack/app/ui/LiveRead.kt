package gh.moneytrack.app.ui

import gh.moneytrack.core.Ledger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import uniffi.mt_ffi.ChangedTable

/** Keeps reading through a rotation, and stops once the screen has really gone. */
private const val STOP_AFTER_MILLIS = 5_000L

/**
 * A screen's figures, read from the ledger and read again whenever [inputs] change or a
 * write to any of [tables] commits.
 *
 * Inputs and writes feed one conflated stream, and each read runs to the end before the next
 * starts. A read is never cancelled for a newer signal: under a steady run of writes that
 * would cancel every read and the screen would never settle. Signals that arrive during one
 * read become a single read after it.
 *
 * Reads run on [reading], off the main thread: they cross into Rust and format every row.
 * A read that throws becomes [unreadable]'s state rather than ending the stream, so the next
 * write or input tries again; a subscription that fails does too, and [retry] starts over
 * from subscribing so a person need not wait for some unrelated write.
 *
 * @param unreadable turns a failure into state, given the input it was reading for, or null
 *   when it was the subscription that failed.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class LiveRead<I, T>(
    scope: CoroutineScope,
    private val ledger: Ledger,
    private val tables: Set<ChangedTable>,
    private val inputs: Flow<I>,
    initial: T,
    reading: CoroutineDispatcher,
    private val read: suspend (I) -> T,
    private val unreadable: (input: I?, failure: Throwable) -> T,
) {
    /** Bumped by [retry]; each value is a fresh attempt, subscription and all. */
    private val attempts = MutableStateFlow(0)

    val state: StateFlow<T> = attempts
        .flatMapLatest { watched() }
        .flowOn(reading)
        .stateIn(scope, SharingStarted.WhileSubscribed(STOP_AFTER_MILLIS), initial)

    /** Tries again after a failure: subscribes afresh and reads. */
    fun retry() {
        attempts.value += 1
    }

    private fun watched(): Flow<T> = combine(inputs, ledger.touches(tables)) { input, _ -> input }
        .conflate()
        .map { input -> readOrSay(input) }
        // What lands here is a failure to subscribe — or an Error from below, such as the
        // native library failing to link. Either way nothing can be shown.
        .catch { failure -> emit(unreadable(null, failure)) }

    private suspend fun readOrSay(input: I): T = try {
        read(input)
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failure: Exception) {
        unreadable(input, failure)
    }
}
