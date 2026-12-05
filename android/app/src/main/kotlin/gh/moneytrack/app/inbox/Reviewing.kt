package gh.moneytrack.app.inbox

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.insights.Report
import gh.moneytrack.app.insights.failedReport
import gh.moneytrack.app.ui.LiveRead
import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.core.Ledger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mt_ffi.AcceptanceDto
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.ChangedTable
import uniffi.mt_ffi.InboxDto
import uniffi.mt_ffi.InboxLineDto
import uniffi.mt_ffi.StoreException

/** The most lines one acceptance may carry; Rust refuses more. */
const val MOST_ACCEPTED = 500

/** What the inbox screen reads. */
data class InboxData(val inbox: InboxDto, val categories: List<CategoryDto>, val accountNames: Map<String, String>)

/**
 * Whether a line can go in without a person looking: nothing in the ledger it might already
 * be, and no line from another file that looks like the same movement.
 */
fun isClear(line: InboxLineDto): Boolean = line.suspects.isEmpty() && line.twins.isEmpty()

/** The category a line will be filed under: the one chosen here, or the one proposed. */
fun categoryFor(line: InboxLineDto, chosen: Map<String, String?>): String? =
    if (line.id in chosen) chosen[line.id] else line.candidate.categoryId

/** "Showing the oldest 200 of 230", or nothing when every waiting line is shown. */
fun shownOf(inbox: InboxDto): String? =
    if (inbox.total.toInt() > inbox.lines.size) "Showing the oldest ${inbox.lines.size} of ${inbox.total}." else null

/** Where a line came from: "november.csv, line 7". */
fun origin(line: InboxLineDto): String? {
    val name = line.fileName ?: return line.lineNo?.let { "Line $it" }
    return line.lineNo?.let { "$name, line $it" } ?: name
}

/** What a twin is, for the warning under its line. */
fun twinText(line: InboxLineDto): List<String> = line.twins.map { twin ->
    val where = twin.fileName?.let { name -> twin.lineNo?.let { "$name, line $it" } ?: name } ?: "another file"
    "Also in $where: ${twin.label}"
}

/** The last action, said back. */
data class Done(val sentence: String)

/** Reviewing imported lines: accepting, merging and rejecting them. */
class InboxViewModel(
    private val ledger: Ledger,
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val live = LiveRead(
        viewModelScope, ledger,
        setOf(ChangedTable.INBOX_ITEMS, ChangedTable.TRANSACTIONS, ChangedTable.CATEGORIES, ChangedTable.ACCOUNTS),
        flowOf(Unit), Report.Loading, reading,
        read = {
            Report.Ready(InboxData(ledger.inbox(), ledger.categories(), ledger.accounts().associate { it.id to it.name }))
        },
        unreadable = failedReport<Unit>("the lines waiting for review"),
    )
    val report: StateFlow<Report<InboxData>> = live.state

    private val mutableChosen = MutableStateFlow<Map<String, String?>>(emptyMap())

    /** Categories picked here, by line; a line not in it keeps its proposed one. */
    val chosen: StateFlow<Map<String, String?>> = mutableChosen.asStateFlow()

    private val mutableRejecting = MutableStateFlow<String?>(null)

    /** The line whose rejection is being confirmed. */
    val rejecting: StateFlow<String?> = mutableRejecting.asStateFlow()

    private val mutableDone = MutableStateFlow<Done?>(null)
    val done: StateFlow<Done?> = mutableDone.asStateFlow()

    private val mutableProblem = MutableStateFlow<String?>(null)
    val problem: StateFlow<String?> = mutableProblem.asStateFlow()

    private val mutableIsBusy = MutableStateFlow(false)

    /** A decision is being written; another waits rather than racing it. */
    val isBusy: StateFlow<Boolean> = mutableIsBusy.asStateFlow()

    /** Files [line] under [categoryId] when it is accepted, or under none. */
    fun choose(line: InboxLineDto, categoryId: String?) = mutableChosen.update { it + (line.id to categoryId) }

    /** Accepts one line into the ledger under its category. */
    fun accept(line: InboxLineDto) {
        val acceptance = AcceptanceDto(line.id, categoryFor(line, mutableChosen.value))
        busy("accept inbox line ${line.id}", "That line was not added. Try again.") {
            ledger.acceptLines(listOf(acceptance))
            forget(listOf(line.id))
            mutableDone.value = Done("Added “${line.candidate.label}” to the ledger.")
        }
    }

    /**
     * Accepts every clear line shown, each under its category; a line with a suspect or a
     * twin is left for a person to look at. More than one acceptance allows goes in batches,
     * each all or nothing.
     */
    fun acceptClear(lines: List<InboxLineDto>) {
        val clear = lines.filter(::isClear)
        if (clear.isEmpty()) return
        val chosen = mutableChosen.value
        val operation = "accept ${clear.size} clear inbox lines"
        busy(operation, "Those lines were not added. Try again.") {
            var added = 0
            for (batch in clear.chunked(MOST_ACCEPTED)) {
                try {
                    ledger.acceptLines(batch.map { AcceptanceDto(it.id, categoryFor(it, chosen)) })
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Exception) {
                    if (added == 0) throw failure
                    // Earlier batches are in for good; say so rather than "not added".
                    mutableDone.value = Done("Added $added to the ledger.")
                    mutableProblem.value = refusalOr(failure, "The other ${clear.size - added} were not added. Try again.", operation)
                    return@busy
                }
                added += batch.size
                forget(batch.map { it.id })
            }
            val left = lines.size - clear.size
            mutableDone.value = Done(
                "Added $added to the ledger." + if (left > 0) " ${if (left == 1) "1 line needs" else "$left lines need"} a look first." else "",
            )
        }
    }

    /** Settles [line] as the same as the ledger row [transactionId]; nothing new is written. */
    fun merge(line: InboxLineDto, transactionId: String) {
        busy("merge inbox line ${line.id} into $transactionId", "That line was not matched. Try again.") {
            ledger.mergeLine(line.id, transactionId)
            forget(listOf(line.id))
            mutableDone.value = Done("Matched “${line.candidate.label}” to the row already in the ledger.")
        }
    }

    /** Asks to reject [lineId], or, given null, stops asking. */
    fun askToReject(lineId: String?) {
        mutableRejecting.value = lineId
    }

    /**
     * Rejects the line being asked about. For good: importing the file again counts it as
     * already seen, which is why it is asked first.
     */
    fun reject() {
        val lineId = mutableRejecting.value ?: return
        busy("reject inbox line $lineId", "That line was not removed. Try again.") {
            ledger.rejectLine(lineId)
            mutableRejecting.value = null
            forget(listOf(lineId))
            mutableDone.value = Done("Removed the line. It won't come back if the file is imported again.")
        }
    }

    fun retry() = live.retry()

    private fun forget(lineIds: List<String>) = mutableChosen.update { it - lineIds.toSet() }

    /** Runs one decision, holding every other until it ends. */
    private fun busy(operation: String, sentence: String, work: suspend () -> Unit) {
        if (mutableIsBusy.value) return
        mutableIsBusy.value = true
        mutableProblem.value = null
        mutableDone.value = null
        viewModelScope.launch {
            try {
                work()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (gone: StoreException.NotFound) {
                mutableProblem.value = refusalOr(gone, "That line or row is no longer there.", operation)
            } catch (failure: Exception) {
                mutableProblem.value = refusalOr(failure, sentence, operation)
            } finally {
                mutableIsBusy.value = false
            }
        }
    }
}
