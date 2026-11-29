package gh.moneytrack.app.ui

import java.util.logging.Level
import java.util.logging.Logger

/** Where failures are written for whoever debugs them. On a phone this lands in logcat. */
private val failures: Logger = Logger.getLogger("gh.moneytrack.app")

/**
 * Logs [failure] with the [operation] it broke and the ids that identify it, and returns
 * [sentence] for the screen.
 *
 * The two audiences want different things. The person needs to know what did not happen
 * and what to do; a store error's own text is for a developer, and can carry ids that mean
 * nothing on a phone. So the detail goes to the log and the screen gets plain words.
 */
fun reported(sentence: String, operation: String, failure: Throwable): String {
    logFailure(operation, failure)
    return sentence
}

/** Logs [failure] with the [operation] it broke, for a failure no screen shows. */
fun logFailure(operation: String, failure: Throwable) {
    failures.log(Level.WARNING, operation, failure)
}
