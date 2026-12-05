package gh.moneytrack.app.ui

import java.util.logging.Level
import java.util.logging.Logger
import uniffi.mt_ffi.StoreException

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

/** Logs something that went as intended but is worth knowing when debugging. No ids or text a person typed. */
fun logNote(operation: String, detail: String) {
    failures.log(Level.INFO, "$operation: $detail")
}

/**
 * The store's own refusal when it is one a person can act on — "it has a budget; remove the
 * budget first", an overlapping limit, a date too far back — and otherwise [sentence]. The
 * detail is logged either way, with the [operation] it broke.
 */
fun refusalOr(failure: Exception, sentence: String, operation: String): String {
    val said = reported(sentence, operation, failure)
    val refusal = (failure as? StoreException.Invalid)?.reason ?: return said
    return refusal.replaceFirstChar(Char::uppercaseChar) + "."
}

