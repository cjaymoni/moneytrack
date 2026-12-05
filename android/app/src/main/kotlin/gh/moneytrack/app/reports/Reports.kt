package gh.moneytrack.app.reports

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.NO_FILE_PICKER
import gh.moneytrack.app.ui.SaveTarget
import gh.moneytrack.app.ui.ScratchFolder
import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.core.Ledger
import java.io.File
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The folder under the app's cache where a report waits for the save dialog. */
const val REPORT_SCRATCH = "reports"

/** Where saving a report is. */
sealed interface ReportStep {
    data object Idle : ReportStep

    /** Choosing the period and format; [problem] says why the last try did not get further. */
    data class Choosing(val problem: String? = null) : ReportStep

    /** The report is written to a scratch file; the save dialog should open for [fileName]. */
    data class ReadyToSave(val fileName: String, val format: ReportFormat) : ReportStep
}

/**
 * Saving a report on a month or a year, as a PDF or a CSV, where the person chooses.
 *
 * The report is made first, into a file in [scratch], and only then is the save dialog
 * opened: a failure to make it is said in the dialog that asked, and never leaves an empty
 * file behind in Drive. Choosing again after a failure starts from what was chosen.
 */
class ReportViewModel(
    private val ledger: Ledger,
    scratch: File,
    private val zone: ZoneId,
    private val pdf: ReportWriter,
    private val today: () -> LocalDate = { LocalDate.now(zone) },
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val scratchFolder = ScratchFolder(scratch, "report")

    private val mutableStep = MutableStateFlow<ReportStep>(ReportStep.Idle)
    val step: StateFlow<ReportStep> = mutableStep.asStateFlow()

    private val mutableChoice = MutableStateFlow(ReportChoice.startingAt(YearMonth.from(today()), today()))
    val choice: StateFlow<ReportChoice> = mutableChoice.asStateFlow()

    private val mutableDone = MutableStateFlow<String?>(null)

    /** Said once a report is saved, until [doneShown]. */
    val done: StateFlow<String?> = mutableDone.asStateFlow()

    private val mutableIsBusy = MutableStateFlow(false)
    val isBusy: StateFlow<Boolean> = mutableIsBusy.asStateFlow()

    /** The made report waiting for the save dialog. */
    private var pending: File? = null

    private val swept: Job = viewModelScope.launch(io) { scratchFolder.sweep() }

    /** Opens the choice on [month]'s report, or this month's if that has not started. */
    fun start(month: YearMonth) {
        if (mutableIsBusy.value) return
        endFlow()
        mutableDone.value = null
        mutableChoice.value = ReportChoice.startingAt(month, today()).copy(format = mutableChoice.value.format)
        mutableStep.value = ReportStep.Choosing()
    }

    fun chooseKind(kind: PeriodKind) = change { it.copy(kind = kind) }

    fun chooseFormat(format: ReportFormat) = change { it.copy(format = format) }

    fun earlier() = change { it.earlier() }

    fun later() = change { it.later(today()) }

    /** Whether a later month or year can be chosen; [ReportChoice.canGoLater] on today. */
    fun canGoLater(): Boolean = mutableChoice.value.canGoLater(today())

    /** Makes the chosen report, then asks where to save it. */
    fun make() {
        val chosen = mutableChoice.value
        if (mutableStep.value !is ReportStep.Choosing) return
        if (!chosen.isOffered(today())) {
            // Reachable only by a day turning over a month or year boundary backwards; say so rather than ask Rust.
            mutableStep.value = ReportStep.Choosing(NOT_OFFERED)
            return
        }
        work("make a report on ${chosen.period.fileStem}", NOT_MADE) {
            val period = chosen.period
            val file = scratchFolder.fresh("report", chosen.format.extension)
            pending = file
            when (chosen.format) {
                ReportFormat.CSV -> {
                    val text = ledger.reportCsv(period.firstDay, period.lastDay, zone)
                    withContext(io) { file.writeText(text, Charsets.UTF_8) }
                }
                ReportFormat.PDF -> {
                    val report = ledger.report(period.firstDay, period.lastDay, zone)
                    withContext(io) { pdf.write(report, period, file) }
                }
            }
            mutableStep.value = ReportStep.ReadyToSave(chosen.fileName, chosen.format)
        }
    }

    /** Copies the made report to where the person chose. */
    fun save(target: SaveTarget) {
        if (mutableIsBusy.value) {
            // Nothing will be written into the file the dialog just made, so it goes.
            viewModelScope.launch(io) { target.discardIfEmpty() }
            return
        }
        val file = pending
        if (file == null || mutableStep.value !is ReportStep.ReadyToSave) {
            // The process was replaced while the save dialog was open, and the made report
            // went with it; the file the dialog made would stay empty.
            endFlow()
            mutableStep.value = ReportStep.Choosing(NO_LONGER_READY)
            viewModelScope.launch(io) { target.discardIfEmpty() }
            return
        }
        work("save a report", NOT_SAVED) {
            withContext(io) { target.write(file) }
            endFlow()
            mutableDone.value = SAVED
        }
    }

    /** The save dialog was closed without choosing: back to the choice, nothing lost. */
    fun saveCancelled() {
        if (mutableIsBusy.value) return
        dropPending()
        mutableStep.value = ReportStep.Choosing()
    }

    /** The save dialog could not be opened: back to the choice, saying why. */
    fun noFilePicker() {
        dropPending()
        mutableStep.value = ReportStep.Choosing(NO_FILE_PICKER)
    }

    /** Closes the flow at any step. */
    fun cancel() {
        if (mutableIsBusy.value) return
        endFlow()
    }

    /** The saved message has been shown. */
    fun doneShown() {
        mutableDone.value = null
    }

    override fun onCleared() {
        dropPending()
    }

    private fun change(update: (ReportChoice) -> ReportChoice) {
        if (mutableIsBusy.value) return
        mutableChoice.value = update(mutableChoice.value)
        if (mutableStep.value is ReportStep.Choosing) mutableStep.value = ReportStep.Choosing()
    }

    /**
     * Runs one step, holding every other until it ends. A failure goes back to the choice
     * and says why; the made file goes with it.
     */
    private fun work(operation: String, sentence: String, step: suspend () -> Unit) {
        if (mutableIsBusy.value) return
        mutableIsBusy.value = true
        viewModelScope.launch {
            try {
                swept.join()
                step()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                dropPending()
                mutableStep.value = ReportStep.Choosing(refusalOr(failure, sentence, operation))
            } finally {
                mutableIsBusy.value = false
            }
        }
    }

    private fun endFlow() {
        dropPending()
        mutableStep.value = ReportStep.Idle
    }

    private fun dropPending() {
        pending?.let(scratchFolder::remove)
        pending = null
    }

    companion object {
        const val NOT_MADE = "The report could not be made. Nothing in the ledger has changed."
        const val NOT_SAVED = "The report was not saved. Try again."
        const val NO_LONGER_READY = "That report is no longer ready. Save it again."
        const val NOT_OFFERED = "Choose a month or year that has started."
        const val SAVED = "Report saved."
    }
}
