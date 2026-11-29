package gh.moneytrack.app.insights

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.balanceText
import gh.moneytrack.app.ui.dayName
import gh.moneytrack.app.ui.isNegative
import gh.moneytrack.app.ui.localDate
import gh.moneytrack.app.ui.monthName
import gh.moneytrack.app.ui.yearMonth
import java.time.YearMonth
import java.time.ZoneId
import uniffi.mt_ffi.BreakdownDto
import uniffi.mt_ffi.DailyDto
import uniffi.mt_ffi.OutlookDto
import uniffi.mt_ffi.TrendDto

/**
 * Your money over time: money in and out month by month, one picked month by day and by
 * category, and each account's balance over the next three months.
 */
@Composable
fun TrendsTab(viewModel: TrendsViewModel, onSeeMonth: (YearMonth) -> Unit, onSeeForecast: () -> Unit) {
    val range by viewModel.range.collectAsStateWithLifecycle()
    val picked by viewModel.picked.collectAsStateWithLifecycle()
    val trend by viewModel.trend.collectAsStateWithLifecycle()
    val daily by viewModel.daily.collectAsStateWithLifecycle()
    val spending by viewModel.spending.collectAsStateWithLifecycle()
    val balances by viewModel.balances.collectAsStateWithLifecycle()
    val zone = viewModel.zone

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
        verticalArrangement = Arrangement.spacedBy(Spacing.C6),
    ) {
        Choice(TREND_RANGES, range, label = { "$it months" }, onChoose = viewModel::showMonths)

        ReportOr(trend, viewModel::retry) { trends ->
            if (trends.isEmpty()) {
                Help("Add an account to see charts.")
                return@ReportOr
            }
            trends.forEach { each -> MonthsBlock(each, isOneOfMany = trends.size > 1, picked = picked, onPick = viewModel::pick) }

            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
                SectionHeading("Spending day by day in ${monthName(picked)}")
                ReportOr(daily.about(picked) { it.first }, viewModel::retry) { (_, days) -> days.forEach { DaysBlock(it) } }
            }

            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
                SectionHeading("Where the money went in ${monthName(picked)}")
                ReportOr(spending.about(picked) { it.month }, viewModel::retry) { shown ->
                    shown.breakdowns.forEach { CategoriesBlock(it) }
                    TextButton(onClick = { onSeeMonth(shown.month) }) { Text("See this month in detail") }
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
                SectionHeading("Balance over the next $TRENDS_AHEAD_DAYS days")
                ReportOr(balances, viewModel::retry) { outlooks ->
                    outlooks.forEach { BalanceBlock(it, zone) }
                    if (outlooks.isNotEmpty()) TextButton(onClick = onSeeForecast) { Text("See the forecast") }
                }
            }
        }
    }
}

@Composable
private fun MonthsBlock(trend: TrendDto, isOneOfMany: Boolean, picked: YearMonth, onPick: (YearMonth) -> Unit) {
    val currency = trend.currency
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
        SectionHeading(if (isOneOfMany) "Money in and out, $currency" else "Money in and out")
        MonthKey()
        Help("In $currency. Pick a month to see where its spending went.")
        if (isQuiet(trend)) {
            Help("Nothing came in or went out in these months. Once you add transactions, each month shows here.")
        } else {
            MonthBars(trend, picked, onPick)
            trend.months.firstOrNull { yearMonth(it.month) == picked }?.let { month ->
                Text(monthFigures(month, currency), style = MaterialTheme.typography.bodyMedium)
            }
        }
        FigureTable(
            headers = listOf("Month", "Money in", "Money out", "Difference"),
            rows = trend.months.map { month ->
                listOf(
                    TableCell(monthName(yearMonth(month.month))),
                    TableCell(balanceText(month.income)),
                    TableCell(balanceText(month.spending)),
                    TableCell(balanceText(month.net), isShort = isNegative(month.net)),
                )
            },
        )
    }
}

@Composable
private fun DaysBlock(daily: DailyDto) {
    val summary = dailySummary(daily)
    if (summary == null) {
        Help("Nothing spent in ${daily.currency} this month.")
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
        Text(summary, style = MaterialTheme.typography.bodyMedium)
        DayBars(daily)
        FigureTable(
            headers = listOf("Date", "Money out"),
            rows = daily.days.filter { it.spending.minorUnits > 0 }.map { day ->
                listOf(TableCell(dayName(localDate(day.date))), TableCell(balanceText(day.spending)))
            },
        )
    }
}

@Composable
private fun CategoriesBlock(breakdown: BreakdownDto) {
    val palette = MoneytrackTheme.palette
    val spending = breakdown.spending
    if (spending.lines.isEmpty()) {
        Help("No spending in ${breakdown.currency} this month.")
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
        Help("${balanceText(spending.total)} ${breakdown.currency} in all. Each bar is that category's share.")
        spending.lines.forEach { line ->
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
                Row {
                    Text(
                        line.name ?: "No category",
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (line.categoryId == null) palette.inkMuted else palette.ink,
                        modifier = Modifier.weight(1f),
                    )
                    Text("${balanceText(line.total)} · ${line.share.label}", style = MaterialTheme.typography.bodyMedium)
                }
                ShareBar(line.share.basisPoints, palette.chartOut, SHARE_BAR_THICK)
            }
        }
    }
}

@Composable
private fun BalanceBlock(outlook: OutlookDto, zone: ZoneId) {
    val palette = MoneytrackTheme.palette
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        Row {
            Text(outlook.account.name, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
            Text(
                " · ${balanceAheadLine(outlook, zone)}",
                style = MaterialTheme.typography.bodyMedium,
                color = if (isNegative(outlook.low)) palette.grade else palette.inkSecondary,
            )
        }
        BalanceLine(outlook, zone)
    }
}
