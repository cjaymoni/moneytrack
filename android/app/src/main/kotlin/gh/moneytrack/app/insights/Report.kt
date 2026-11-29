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

/** What a figure is read from, and so the writes after which it is read again. */
internal val INSIGHT_READS = setOf(ChangedTable.ACCOUNTS, ChangedTable.TRANSACTIONS, ChangedTable.CATEGORIES)

/** Said in place of a chart whose figures could not be worked out. */
const val INSIGHTS_UNREADABLE = "These figures could not be worked out just now. Nothing in the ledger has changed."

/** A failed read as a [Report.Failed], logged with what was being read. */
internal fun <I> failedReport(what: String): (I?, Throwable) -> Report<Nothing> = { input, failure ->
    Report.Failed(reported(INSIGHTS_UNREADABLE, "work out $what${input?.takeUnless { it == Unit }?.let { " for $it" }.orEmpty()}", failure))
}
