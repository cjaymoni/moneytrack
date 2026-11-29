package gh.moneytrack.app.sorting

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.insights.Report
import gh.moneytrack.app.insights.failedReport
import gh.moneytrack.app.ui.LiveRead
import gh.moneytrack.app.ui.logFailure
import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.core.Ledger
import java.time.Instant
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.ChangedTable
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.LessonDto
import uniffi.mt_ffi.MatchedField
import uniffi.mt_ffi.StoreException
import uniffi.mt_ffi.TransactionDto

/** The most rows one filing may carry; Rust refuses more. */
const val MOST_FILED = 500

/** Rows filed under nothing, with one payee and one direction: sorted together. */
data class PayeeGroup(
    /** Direction, field and payee, lower-cased: what makes two rows the same group. */
    val key: String,
    /** The payee as the newest row spells it. */
    val payee: String,
    /** Whether the payee is the counterparty or, lacking one, the label. */
    val field: MatchedField,
    val direction: Direction,
    /** Newest first. */
    val rows: List<TransactionDto>,
)

/**
 * The uncategorised rows grouped by who they were with, as the web groups them: by the
 * counterparty, or the label when there is none, ignoring case and the space around it, and
 * never mixing money in with money out. Biggest groups first, then by payee.
 */
fun groupByPayee(rows: List<TransactionDto>): List<PayeeGroup> =
    rows
        .groupBy { row ->
            val (payee, field) = payeeOf(row)
            "${row.direction}|$field|${payee.lowercase(Locale.UK)}"
        }
        .map { (key, members) ->
            val newestFirst = members.sortedByDescending { Instant.parse(it.bookedAt) }
            val (payee, field) = payeeOf(newestFirst.first())
            PayeeGroup(key, payee, field, newestFirst.first().direction, newestFirst)
        }
        .sortedWith(compareByDescending<PayeeGroup> { it.rows.size }.thenBy { it.payee.lowercase(Locale.UK) }.thenBy { it.key })

private fun payeeOf(row: TransactionDto): Pair<String, MatchedField> {
    val counterparty = row.counterparty?.trim().orEmpty()
    return if (counterparty.isNotEmpty()) counterparty to MatchedField.COUNTERPARTY else row.label.trim() to MatchedField.LABEL
}

/** "3 transactions · money out". */
fun groupSummary(group: PayeeGroup): String {
    val noun = if (group.rows.size == 1) "transaction" else "transactions"
    val way = if (group.direction == Direction.OUT) "money out" else "money in"
    return "${group.rows.size} $noun · $way"
}

/** Everything the sorting screen reads. */
data class SortData(val groups: List<PayeeGroup>, val categories: List<CategoryDto>, val accountNames: Map<String, String>)

/** The last filing, for its Undo. */
data class Filed(val count: Int, val payee: String, val categoryName: String, val ids: List<String>)

/** Sorting the rows filed under nothing, a payee at a time, learning as it goes. */
class SortViewModel(
    private val ledger: Ledger,
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val live = LiveRead(
        viewModelScope, ledger, setOf(ChangedTable.TRANSACTIONS, ChangedTable.CATEGORIES, ChangedTable.ACCOUNTS), flowOf(Unit), Report.Loading, reading,
        read = {
            Report.Ready(
                SortData(
                    groups = groupByPayee(ledger.uncategorised()),
                    categories = ledger.categories(),
                    accountNames = ledger.accounts().associate { it.id to it.name },
                ),
            )
        },
        unreadable = failedReport<Unit>("the transactions to sort"),
    )
    val report: StateFlow<Report<SortData>> = live.state

    private val mutableForgetting = MutableStateFlow<Set<String>>(emptySet())

    /** Groups whose "file future ones the same way" box is unticked; ticked is the default. */
    val forgetting: StateFlow<Set<String>> = mutableForgetting.asStateFlow()

    private val mutableFiled = MutableStateFlow<Filed?>(null)
    val filed: StateFlow<Filed?> = mutableFiled.asStateFlow()

    private val mutableProblem = MutableStateFlow<String?>(null)
    val problem: StateFlow<String?> = mutableProblem.asStateFlow()

    private val mutableIsBusy = MutableStateFlow(false)

    /** A filing or an undo is being written; another waits rather than racing it. */
    val isBusy: StateFlow<Boolean> = mutableIsBusy.asStateFlow()

    fun setRemember(group: PayeeGroup, remember: Boolean) =
        mutableForgetting.update { if (remember) it - group.key else it + group.key }

        /**
     * Files the whole group under [category], learning the payee unless told not to. A group
     * bigger than one filing allows goes in batches, the rule learned with the first.
     */
    fun file(group: PayeeGroup, category: CategoryDto, categoryName: String) {
        if (mutableIsBusy.value) return
        val ids = group.rows.map { it.id }
        val lesson = if (group.key in mutableForgetting.value) null else LessonDto(group.field, group.payee)
        busy("file ${ids.size} rows from a payee", "Those were not filed. Try again.") {
            ids.chunked(MOST_FILED).forEachIndexed { index, batch ->
                ledger.fileMany(batch, category.id, lesson.takeIf { index == 0 })
            }
            mutableFiled.value = Filed(ids.size, group.payee, categoryName, ids)
        }
    }

    /**
     * Takes the last filing back. The rule it learned stays, as on the web. If one of its
     * rows has since been deleted the filing can no longer be undone as one, and the offer
     * goes rather than failing every time it is tapped.
     */
    fun undo() {
        val last = mutableFiled.value ?: return
        if (mutableIsBusy.value) return
        busy("undo filing ${last.ids.size} rows", "That was not undone. Try again.", onGone = {
            mutableFiled.value = null
            "That filing can't be undone any more: one of its transactions has since been deleted."
        }) {
            last.ids.chunked(MOST_FILED).forEach { batch -> ledger.fileMany(batch, null, null) }
            mutableFiled.value = null
        }
    }

    fun retry() = live.retry()

        /**
     * Runs one write, holding every other until it ends. [onGone], when given, answers a
     * row that is no longer there with its own sentence.
     */
    private fun busy(operation: String, sentence: String, onGone: (() -> String)? = null, work: suspend () -> Unit) {
        mutableIsBusy.value = true
        mutableProblem.value = null
        viewModelScope.launch {
            try {
                work()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: StoreException.NotFound) {
                mutableProblem.value = onGone?.invoke()?.also { logFailure(operation, failure) } ?: refusalOr(failure, sentence, operation)
            } catch (failure: Exception) {
                mutableProblem.value = refusalOr(failure, sentence, operation)
            } finally {
                mutableIsBusy.value = false
            }
        }
    }
}
