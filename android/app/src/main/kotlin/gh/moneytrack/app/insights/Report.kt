package gh.moneytrack.app.insights

import gh.moneytrack.app.ui.reported
import uniffi.mt_ffi.ChangedTable

/** One set of figures on an insights screen: still coming, here, or not to be had. */
sealed interface Report<out T> {
    data object Loading : Report<Nothing>

    data class Ready<T>(val value: T) : Report<T>

    /** [reason] is for the person; the detail went to the log. */
    data class Failed(val reason: String) : Report<Nothing>
}

/**
 * This report only if it is about [wanted]; otherwise still loading.
 *
 * A read is never cancelled for a newer input, so for a moment after a new month is picked
 * the last figures are still the old month's. Shown under the new month's heading they
 * would be wrong figures, so until the new ones arrive the section waits.
 */
fun <T, K> Report<T>.about(wanted: K, key: (T) -> K): Report<T> =
    if (this is Report.Ready && key(value) != wanted) Report.Loading else this

/** What a figure is read from, and so the writes after which it is read again. */
internal val INSIGHT_READS = setOf(ChangedTable.ACCOUNTS, ChangedTable.TRANSACTIONS, ChangedTable.CATEGORIES)

/** Said in place of a chart whose figures could not be worked out. */
const val INSIGHTS_UNREADABLE = "These figures could not be worked out just now. Nothing in the ledger has changed."

/** A failed read as a [Report.Failed], logged with what was being read. */
internal fun <I> failedReport(what: String): (I?, Throwable) -> Report<Nothing> = { input, failure ->
    Report.Failed(reported(INSIGHTS_UNREADABLE, "work out $what${input?.takeUnless { it == Unit }?.let { " for $it" }.orEmpty()}", failure))
}
