package gh.moneytrack.app

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.async

/**
 * Something opened once in the background and shared, which is opened again if the last
 * attempt failed.
 *
 * Caching the first attempt for the life of the process would make a passing failure — a
 * Keystore not yet unlocked after a reboot, a full disk — permanent until the app is killed.
 * An attempt that is running, or succeeded, is shared; only a failed one is replaced.
 */
class Reopening<T>(private val scope: CoroutineScope, private val open: suspend () -> T) {
    private var attempt: Deferred<T>? = null

    /** The current attempt, starting a new one if there is none or the last one failed. */
    @Synchronized
    fun current(): Deferred<T> {
        val last = attempt
        // A Deferred that completed exceptionally reports itself cancelled.
        if (last != null && !last.isCancelled) return last
        return scope.async { open() }.also { attempt = it }
    }

    /**
     * Drops the current attempt, so the next [current] opens afresh, and hands it back so
     * whatever it opened can be closed.
     */
    @Synchronized
    fun forget(): Deferred<T>? = attempt.also { attempt = null }
}
