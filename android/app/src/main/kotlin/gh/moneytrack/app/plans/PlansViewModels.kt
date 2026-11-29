package gh.moneytrack.app.plans

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.insights.Report
import gh.moneytrack.app.insights.failedReport
import gh.moneytrack.app.ui.LiveRead
import gh.moneytrack.app.ui.TypedAmount
import gh.moneytrack.app.ui.kindFor
import gh.moneytrack.app.ui.ordered
import gh.moneytrack.app.ui.reported
import gh.moneytrack.app.ui.typedAmount
import gh.moneytrack.core.Ledger
import gh.moneytrack.core.plainText
import java.time.Clock
import java.time.LocalDate
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.BudgetPeriod
import uniffi.mt_ffi.BudgetViewDto
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.CategoryKind
import uniffi.mt_ffi.ChangedTable
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.NewRecurringDto
import uniffi.mt_ffi.RecurrenceFreq
import uniffi.mt_ffi.RecurringViewDto

/** The warnings a person can pick, in basis points of the limit; 0 never warns. */
val WARN_CHOICES = listOf(0, 5_000, 7_000, 8_000, 9_000)
const val DEFAULT_WARN_BPS = 8_000

/** How a warning reads in a picker. */
fun warnLabel(bps: Int): String = if (bps == 0) "Never" else "At ${bps / 100}%"

/** The currency a limit is set in when no account says otherwise: Ghana first. */
private const val FALLBACK_CURRENCY = "GHS"

/** Everything the budgets screen reads. */
data class BudgetsData(
    val views: List<BudgetViewDto>,
    /** Spending categories, roots then children, for the "For" picker. */
    val categories: List<CategoryDto>,
    /** Each currency an account is held in, in account order. */
    val currencies: List<String>,
)

/** The add form, as typed. */
data class BudgetForm(
    val period: BudgetPeriod = BudgetPeriod.MONTHLY,
    /** Null caps all spending. */
    val categoryId: String? = null,
    val limit: String = "",
    /** Null means the first currency held. */
    val currency: String? = null,
    val warnAtBps: Int = DEFAULT_WARN_BPS,
    val problem: String? = null,
    val isSaving: Boolean = false,
)

/** A budget's limit being changed, inline under its row. */
data class BudgetEdit(
    val budgetId: String,
    val currency: String,
    val limit: String,
    val warnAtBps: Int,
    val problem: String? = null,
    val isSaving: Boolean = false,
)

/** Budgets: the limits, setting one, changing one, removing one. */
class BudgetsViewModel(
    private val ledger: Ledger,
    private val clock: Clock = Clock.systemDefaultZone(),
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val live = LiveRead(
        viewModelScope, ledger,
        setOf(ChangedTable.BUDGETS, ChangedTable.TRANSACTIONS, ChangedTable.CATEGORIES, ChangedTable.ACCOUNTS),
        flowOf(Unit), Report.Loading, reading,
        read = {
            val accounts = ledger.accounts()
            Report.Ready(
                BudgetsData(
                    views = ledger.budgetViews(today(), clock.zone),
                    categories = ordered(ledger.categories(), CategoryKind.EXPENSE),
                    currencies = accounts.map { it.currency }.distinct(),
                ),
            )
        },
        unreadable = failedReport<Unit>("budgets"),
    )
    val report: StateFlow<Report<BudgetsData>> = live.state

    private val mutableForm = MutableStateFlow(BudgetForm())
    val form: StateFlow<BudgetForm> = mutableForm.asStateFlow()

    private val mutableEdit = MutableStateFlow<BudgetEdit?>(null)
    val edit: StateFlow<BudgetEdit?> = mutableEdit.asStateFlow()

    /** Today on the reader's calendar, which periods and days left are reckoned from. */
    fun today(): LocalDate = LocalDate.now(clock)

    val zone: ZoneId get() = clock.zone

    fun setPeriod(period: BudgetPeriod) = mutableForm.update { it.copy(period = period, problem = null) }
    fun setCategory(categoryId: String?) = mutableForm.update { it.copy(categoryId = categoryId, problem = null) }
    fun setLimit(limit: String) = mutableForm.update { it.copy(limit = limit, problem = null) }
    fun setCurrency(currency: String) = mutableForm.update { it.copy(currency = currency, problem = null) }
    fun setWarn(bps: Int) = mutableForm.update { it.copy(warnAtBps = bps, problem = null) }

    /** Sets the budget in the form. Ignored while one is being set. */
    fun add(currencies: List<String>) {
        val current = mutableForm.value
        if (current.isSaving) return
        val currency = current.currency?.takeIf { it in currencies } ?: currencies.firstOrNull() ?: FALLBACK_CURRENCY
        val minorUnits = positiveAmount(current.limit, currency) { problem ->
            mutableForm.update { it.copy(problem = problem) }
        } ?: return
        mutableForm.update { it.copy(isSaving = true, problem = null) }
        viewModelScope.launch {
            try {
                ledger.createBudget(current.categoryId, current.period, minorUnits, currency, current.warnAtBps, today())
                // The period, currency and warning stay for the next one; what it caps does not.
                mutableForm.update { it.copy(limit = "", categoryId = null, isSaving = false) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableForm.update {
                    it.copy(isSaving = false, problem = refusalOr(failure, "The budget was not set. Try again.", "set a ${current.period} budget in $currency"))
                }
            }
        }
    }

    /** Opens the change form under [view], or closes it if it is already open there. */
    fun toggleEditing(view: BudgetViewDto) {
        mutableEdit.update { open ->
            if (open?.budgetId == view.budget.id) {
                null
            } else {
                BudgetEdit(
                    budgetId = view.budget.id,
                    currency = view.budget.cap.currency,
                    limit = view.budget.cap.plainText(),
                    warnAtBps = view.budget.warnAtBps.toInt(),
                )
            }
        }
    }

    fun setEditLimit(limit: String) = mutableEdit.update { it?.copy(limit = limit, problem = null) }
    fun setEditWarn(bps: Int) = mutableEdit.update { it?.copy(warnAtBps = bps, problem = null) }
    fun cancelEditing() {
        mutableEdit.value = null
    }

    /** Saves the change form. Applies from this period on; earlier periods keep theirs. */
    fun saveEdit() {
        val open = mutableEdit.value ?: return
        if (open.isSaving) return
        val minorUnits = positiveAmount(open.limit, open.currency) { problem ->
            mutableEdit.update { it?.copy(problem = problem) }
        } ?: return
        mutableEdit.update { it?.copy(isSaving = true, problem = null) }
        viewModelScope.launch {
            try {
                ledger.changeBudget(open.budgetId, MoneyDto(minorUnits, open.currency), open.warnAtBps, today())
                mutableEdit.value = null
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableEdit.update {
                    it?.copy(isSaving = false, problem = refusalOr(failure, "The limit was not changed. Try again.", "change budget ${open.budgetId}"))
                }
            }
        }
    }

    /** Removes the budget whose change form is open. */
    fun remove() {
        val open = mutableEdit.value ?: return
        if (open.isSaving) return
        mutableEdit.update { it?.copy(isSaving = true, problem = null) }
        viewModelScope.launch {
            try {
                ledger.deleteBudget(open.budgetId)
                mutableEdit.value = null
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableEdit.update {
                    it?.copy(isSaving = false, problem = reported("The budget was not removed. Try again.", "remove budget ${open.budgetId}", failure))
                }
            }
        }
    }

    fun retry() = live.retry()
}

/** Everything the repeating screen reads. */
data class RecurringData(
    val views: List<RecurringViewDto>,
    val accounts: List<AccountDto>,
    val categories: List<CategoryDto>,
)

/** The "repeats every" counts a person can pick, as on the web. */
val INTERVAL_CHOICES = listOf(1, 2, 3, 4, 6)

/** The add form, as typed. */
data class SeriesForm(
    val direction: Direction = Direction.OUT,
    val amount: String = "",
    val categoryId: String? = null,
    val label: String = "",
    /** Null means the first account. */
    val accountId: String? = null,
    val interval: Int = 1,
    val freq: RecurrenceFreq = RecurrenceFreq.MONTHLY,
    val startsOn: LocalDate,
    val endsOn: LocalDate? = null,
    val problem: String? = null,
    val isSaving: Boolean = false,
)

/** Repeating rows: the series, starting one, stopping one. */
class RecurringViewModel(
    private val ledger: Ledger,
    private val clock: Clock = Clock.systemDefaultZone(),
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val live = LiveRead(
        viewModelScope, ledger,
        setOf(ChangedTable.RECURRING, ChangedTable.ACCOUNTS, ChangedTable.CATEGORIES),
        flowOf(Unit), Report.Loading, reading,
        read = { Report.Ready(RecurringData(ledger.recurringViews(today()), ledger.accounts(), ledger.categories())) },
        unreadable = failedReport<Unit>("the repeating payments"),
    )
    val report: StateFlow<Report<RecurringData>> = live.state

    private val mutableForm = MutableStateFlow(SeriesForm(startsOn = today()))
    val form: StateFlow<SeriesForm> = mutableForm.asStateFlow()

    private val mutableStopping = MutableStateFlow<String?>(null)

    /** The series whose "Stop it" question is open, if any. */
    val stopping: StateFlow<String?> = mutableStopping.asStateFlow()

        private val mutableStopProblem = MutableStateFlow<String?>(null)
    val stopProblem: StateFlow<String?> = mutableStopProblem.asStateFlow()

    private val mutableIsStopping = MutableStateFlow(false)

    /** A stop is being written; "Stop it" waits rather than sending it twice. */
    val isStopping: StateFlow<Boolean> = mutableIsStopping.asStateFlow()

    /** The earliest first date a series may have: a year back, as the store allows. */
    fun earliestStart(): LocalDate = today().minusYears(1).plusDays(1)

    fun today(): LocalDate = LocalDate.now(clock)

    /** A different direction means a different kind of category, so the chosen one goes. */
    fun setDirection(direction: Direction) = mutableForm.update {
        if (it.direction == direction) it else it.copy(direction = direction, categoryId = null, problem = null)
    }
    fun setAmount(amount: String) = mutableForm.update { it.copy(amount = amount, problem = null) }
    fun setCategory(categoryId: String?) = mutableForm.update { it.copy(categoryId = categoryId, problem = null) }
    fun setLabel(label: String) = mutableForm.update { it.copy(label = label, problem = null) }
    fun setAccount(accountId: String) = mutableForm.update { it.copy(accountId = accountId, problem = null) }
    fun setInterval(interval: Int) = mutableForm.update { it.copy(interval = interval, problem = null) }
    fun setFreq(freq: RecurrenceFreq) = mutableForm.update { it.copy(freq = freq, problem = null) }
    fun setStartsOn(day: LocalDate) = mutableForm.update { it.copy(startsOn = day, endsOn = it.endsOn?.takeIf { end -> !end.isBefore(day) }, problem = null) }
    fun setEndsOn(day: LocalDate?) = mutableForm.update { it.copy(endsOn = day, problem = null) }

    /** Starts the series in the form. Ignored while one is being started. */
    fun add(data: RecurringData) {
        val current = mutableForm.value
        if (current.isSaving) return
        val account = data.accounts.firstOrNull { it.id == current.accountId } ?: data.accounts.firstOrNull() ?: return
        val minorUnits = positiveAmount(current.amount, account.currency) { problem ->
            mutableForm.update { it.copy(problem = problem) }
        } ?: return
        val category = data.categories.firstOrNull { it.id == current.categoryId && it.kind == kindFor(current.direction) }
        val label = current.label.trim().ifEmpty { category?.name.orEmpty() }
        if (label.isEmpty()) {
            mutableForm.update { it.copy(problem = "Say what it is, like “Rent”, or pick a category.") }
            return
        }
        val series = NewRecurringDto(
            accountId = account.id,
            direction = current.direction,
            amount = MoneyDto(minorUnits, account.currency),
            categoryId = category?.id,
            label = label,
            counterparty = null,
            freq = current.freq,
            interval = current.interval.toUShort(),
            startsOn = current.startsOn.toString(),
            endsOn = current.endsOn?.toString(),
                        // Reckoned for good at the offset the person is at now, as on the web.
            offsetSeconds = clock.zone.rules.getOffset(clock.instant()).totalSeconds,
        )
        mutableForm.update { it.copy(isSaving = true, problem = null) }
        viewModelScope.launch {
            try {
                                ledger.createRecurring(series, today())
                // The direction, account, cadence and first date stay for the next one.
                mutableForm.update { it.copy(amount = "", label = "", categoryId = null, endsOn = null, isSaving = false) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableForm.update {
                    it.copy(isSaving = false, problem = refusalOr(failure, "The regular payment was not added. Try again.", "start a ${current.freq} series in account ${account.id}"))
                }
            }
        }
    }

    /** Asks whether to stop [recurringId]; asking again for another moves the question. */
    fun askToStop(recurringId: String?) {
        mutableStopping.value = recurringId
        mutableStopProblem.value = null
    }

    /** Stops the series being asked about. */
        fun stop() {
        val id = mutableStopping.value ?: return
        if (mutableIsStopping.value) return
        mutableIsStopping.value = true
        viewModelScope.launch {
            try {
                ledger.stopRecurring(id)
                mutableStopping.value = null
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableStopProblem.value = reported("The regular payment was not stopped. Try again.", "stop series $id", failure)
            } finally {
                mutableIsStopping.value = false
            }
        }
    }

    fun retry() = live.retry()
}

/**
 * Reads [typed] as an amount above nothing in [currency], or says what to fix through
 * [refuse] and returns null.
 */
private fun positiveAmount(typed: String, currency: String, refuse: (String) -> Unit): Long? =
    when (val amount = typedAmount(typed, currency)) {
        is TypedAmount.Refused -> null.also { refuse(amount.problem) }
        is TypedAmount.Read -> if (amount.minorUnits > 0) amount.minorUnits else null.also { refuse("Enter an amount above zero.") }
    }

/**
 * The store's own refusal when it is one a person can act on — an overlapping budget, a
 * first date more than a year back, an amount in another currency — and otherwise a plain
 * sentence, the detail logged either way.
 */
private fun refusalOr(failure: Exception, sentence: String, operation: String): String {
    val refusal = (failure as? uniffi.mt_ffi.StoreException.Invalid)?.reason
    val said = reported(sentence, operation, failure)
    return refusal?.let { it.replaceFirstChar(Char::uppercaseChar) + "." } ?: said
}
