package gh.moneytrack.app.insights

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.LiveRead
import gh.moneytrack.core.Ledger
import java.time.Clock
import java.time.YearMonth
import java.time.ZoneId
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.update
import uniffi.mt_ffi.BreakdownDto
import uniffi.mt_ffi.DailyDto
import uniffi.mt_ffi.OutlookDto
import uniffi.mt_ffi.TrendDto

/** The month-by-month ranges a person can pick, and the one shown first. */
val TREND_RANGES = listOf(6, 12)
const val DEFAULT_TREND_RANGE = 6

/** How far the balance lines on the trends screen look ahead. */
const val TRENDS_AHEAD_DAYS = 90

/** The forecast windows a person can pick, and the one shown first. */
val FORECAST_WINDOWS = listOf(30, 90, 180)
const val DEFAULT_FORECAST_DAYS = 90

/** A month's breakdowns, one per currency, labelled with the month they are for. */
data class SpendingMonth(val month: YearMonth, val breakdowns: List<BreakdownDto>)

/** The current month on the reader's calendar. */
private fun Clock.thisMonth(): YearMonth = YearMonth.now(this)

/**
 * Spending by category, one month at a time. The month moves back freely and forward as far
 * as this one: a month that has not started has nothing to split.
 */
class SpendingViewModel(
    private val ledger: Ledger,
    private val clock: Clock = Clock.systemDefaultZone(),
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val mutableMonth = MutableStateFlow(clock.thisMonth())
    val month: StateFlow<YearMonth> = mutableMonth.asStateFlow()

    private val mutableCurrency = MutableStateFlow<String?>(null)

    /** The currency picked when more than one is held; null means the first. */
    val currency: StateFlow<String?> = mutableCurrency.asStateFlow()

    private val live = LiveRead(
        scope = viewModelScope,
        ledger = ledger,
        tables = INSIGHT_READS,
        inputs = mutableMonth,
        initial = Report.Loading,
        reading = reading,
        read = { month -> Report.Ready(SpendingMonth(month, ledger.breakdown(month, clock.zone))) },
        unreadable = failedReport<YearMonth>("spending by category"),
    )

    val report: StateFlow<Report<SpendingMonth>> = live.state

    /** Whether there is a later month to move to. */
    fun canGoLater(): Boolean = month.value < clock.thisMonth()

    fun earlier() = mutableMonth.update { it.minusMonths(1) }

    fun later() = mutableMonth.update { if (it < clock.thisMonth()) it.plusMonths(1) else it }

    /** Shows [month], held to this month at the latest. */
    fun show(month: YearMonth) {
        mutableMonth.value = minOf(month, clock.thisMonth())
    }

    /** The reader's zone, the one the figures were worked out in. */
    val zone: ZoneId get() = clock.zone

    fun chooseCurrency(currency: String) {
        mutableCurrency.value = currency
    }

    fun retry() = live.retry()
}

/**
 * Money over time: months side by side, one picked month by day and by category, and each
 * account's balance ahead. The window of months always ends with this one; picking a month
 * moves what is shown below it, never the window.
 */
class TrendsViewModel(
    private val ledger: Ledger,
    private val clock: Clock = Clock.systemDefaultZone(),
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val mutableRange = MutableStateFlow(DEFAULT_TREND_RANGE)
    val range: StateFlow<Int> = mutableRange.asStateFlow()

    private val mutablePicked = MutableStateFlow(clock.thisMonth())
    val picked: StateFlow<YearMonth> = mutablePicked.asStateFlow()

    private val trendRead = LiveRead(
        viewModelScope, ledger, INSIGHT_READS, mutableRange, Report.Loading, reading,
        read = { months -> Report.Ready(ledger.trend(clock.thisMonth(), months, clock.zone)) },
        unreadable = failedReport<Int>("money in and out by month"),
    )
    private val dailyRead = LiveRead(
        viewModelScope, ledger, INSIGHT_READS, mutablePicked, Report.Loading, reading,
        read = { month -> Report.Ready(month to ledger.daily(month, clock.zone)) },
        unreadable = failedReport<YearMonth>("spending day by day"),
    )
    private val spendingRead = LiveRead(
        viewModelScope, ledger, INSIGHT_READS, mutablePicked, Report.Loading, reading,
        read = { month -> Report.Ready(SpendingMonth(month, ledger.breakdown(month, clock.zone))) },
        unreadable = failedReport<YearMonth>("spending by category"),
    )
    private val balancesRead = LiveRead(
        viewModelScope, ledger, INSIGHT_READS, flowOf(Unit), Report.Loading, reading,
        read = { Report.Ready(ledger.outlook(clock.instant(), TRENDS_AHEAD_DAYS)) },
        unreadable = failedReport<Unit>("balances ahead"),
    )

    /** The reader's zone, the one the figures were worked out in, for labelling dates. */
    val zone: ZoneId get() = clock.zone

    val trend: StateFlow<Report<List<TrendDto>>> = trendRead.state

    /** The picked month's days, labelled with the month they are for. */
    val daily: StateFlow<Report<Pair<YearMonth, List<DailyDto>>>> = dailyRead.state
    val spending: StateFlow<Report<SpendingMonth>> = spendingRead.state
    val balances: StateFlow<Report<List<OutlookDto>>> = balancesRead.state

    fun showMonths(months: Int) {
        require(months in TREND_RANGES) { "a trend shows one of $TREND_RANGES months, not $months" }
        mutableRange.value = months
    }

    /** Picks [month] to see by day and by category, held to this month at the latest. */
    fun pick(month: YearMonth) {
        mutablePicked.value = minOf(month, clock.thisMonth())
    }

    /** Tries every figure again. A read that had not failed simply reads once more. */
    fun retry() {
        trendRead.retry()
        dailyRead.retry()
        spendingRead.retry()
        balancesRead.retry()
    }
}

/** Each account's balance over the weeks ahead, and the row that runs it short. */
class ForecastViewModel(
    private val ledger: Ledger,
    private val clock: Clock = Clock.systemDefaultZone(),
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val mutableDays = MutableStateFlow(DEFAULT_FORECAST_DAYS)
    val days: StateFlow<Int> = mutableDays.asStateFlow()

    private val live = LiveRead(
        viewModelScope, ledger, INSIGHT_READS, mutableDays, Report.Loading, reading,
        read = { days -> Report.Ready(days to ledger.outlook(clock.instant(), days)) },
        unreadable = failedReport<Int>("the forecast"),
    )

    /** The reader's zone, for labelling the forecast's dates as the figures were reckoned. */
    val zone: ZoneId get() = clock.zone

    /** The outlooks, labelled with the window they are for. */
    val report: StateFlow<Report<Pair<Int, List<OutlookDto>>>> = live.state

    fun lookAhead(days: Int) {
        require(days in FORECAST_WINDOWS) { "a forecast looks $FORECAST_WINDOWS days ahead, not $days" }
        mutableDays.value = days
    }

    fun retry() = live.retry()
}
