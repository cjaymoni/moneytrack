package gh.moneytrack.app

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/**
 * Runs [work]; if it fails or is cancelled, runs [cleanup] where cancellation cannot stop
 * it, then rethrows what stopped [work]. A failure of [cleanup] is attached to that as a
 * suppressed exception rather than replacing it: the reason the work stopped is the one
 * the caller acts on, and a cancellation must stay a cancellation.
 */
suspend fun <T> cleaningUpOnFailure(cleanup: suspend () -> Unit, work: suspend () -> T): T {
    try {
        return work()
    } catch (stopped: Throwable) {
        try {
            withContext(NonCancellable) { cleanup() }
        } catch (alsoFailed: Throwable) {
            stopped.addSuppressed(alsoFailed)
        }
        throw stopped
    }
}
