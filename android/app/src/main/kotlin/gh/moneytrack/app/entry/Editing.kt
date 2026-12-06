package gh.moneytrack.app.entry

import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.core.plainText
import java.time.Instant
import java.time.ZoneId
import uniffi.mt_ffi.StoreException
import uniffi.mt_ffi.TransactionDto
import uniffi.mt_ffi.TxStatus

/**
 * [row] as the entry form's fields, so changing a row uses the same fields and checks as
 * adding one. The date counts as picked, so saving without touching it keeps the row on its
 * own day rather than moving it to today.
 */
fun entryFields(row: TransactionDto, zone: ZoneId): EntryFields = EntryFields(
    direction = row.direction,
    amount = row.amount.plainText(),
    label = row.label,
    counterparty = row.counterparty.orEmpty(),
    categoryId = row.categoryId,
    // A row already filed keeps its category; an unfiled one may still take a suggestion.
    isCategoryByHand = row.categoryId != null,
    date = Instant.parse(row.bookedAt).atZone(zone).toLocalDate(),
    isDateByHand = true,
    isExpected = row.status == TxStatus.PENDING,
)

/**
 * When an edited row is booked. Left on its own day it keeps its exact moment, so it does not
 * jump within that day; moved to another day it takes the new day's moment, as a new entry would.
 */
fun editedMoment(original: Instant, checked: Instant, zone: ZoneId): Instant =
    if (original.atZone(zone).toLocalDate() == checked.atZone(zone).toLocalDate()) original else checked

/** What the delete confirmation asks. Short, because a dialog title is set in display type. */
const val DELETE_QUESTION = "Delete this entry?"

/**
 * The confirmation's body: which row goes, so the person knows it is the right one, and
 * what happens to the balance or the outlook when it does.
 */
fun deleteDetail(label: String, amount: String, isPlanned: Boolean): String {
    val consequence = if (isPlanned) {
        "It comes out of the outlook. A repeating payment keeps its other dates."
    } else {
        "It comes out of the ledger and the balance changes to match."
    }
    return "$label, $amount. $consequence"
}

/** Said when the row being changed was deleted elsewhere, on this phone or another device. */
const val ENTRY_GONE = "This entry is no longer in the ledger. Close this to see the ledger as it is now."

/**
 * Said when the row changed while it was open, here or by sync. The screen has just taken the
 * row as it now stands, so saving again is a choice made knowing, not a blind overwrite.
 */
const val ENTRY_CHANGED =
    "This entry changed while it was open. What you typed is still here: save again to keep it, or close to keep the other change."

/**
 * What to say when changing or deleting a row failed: that it is gone, or changed while it
 * was open, when it is; the store's own reason, when it refused; otherwise [sentence]. Logged
 * either way with [operation].
 */
fun entryRefusal(failure: Exception, sentence: String, operation: String): String {
    val said = refusalOr(failure, sentence, operation)
    return when (failure) {
        is StoreException.NotFound -> ENTRY_GONE
        is StoreException.Conflict -> ENTRY_CHANGED
        else -> said
    }
}
