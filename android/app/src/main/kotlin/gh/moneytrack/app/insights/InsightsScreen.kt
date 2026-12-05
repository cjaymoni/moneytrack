package gh.moneytrack.app.insights

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRowDefaults
import androidx.compose.material3.TabRowDefaults.tabIndicatorOffset
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.reports.ReportFlow
import gh.moneytrack.app.reports.ReportViewModel
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Spacing

/**
 * The three views of the money, as tabs, grouped as "Insights". A hint under each title
 * ("One month by category") does not fit three across a phone, so the phone shows the
 * titles alone; the Mac has room for the hints.
 */
enum class InsightsTab(val title: String) {
    SPENDING("Spending"),
    TRENDS("Trends"),
    FORECAST("Forecast"),
}

/**
 * Insights: spending by category, trends over time, and the forecast, each a tab. Links
 * between them switch tabs — "See this month in detail" opens Spending on that month.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun InsightsScreen(spending: SpendingViewModel, trends: TrendsViewModel, forecast: ForecastViewModel, reports: ReportViewModel) {
    var tab by rememberSaveable { mutableStateOf(InsightsTab.SPENDING) }
    val saved by reports.done.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(saved) {
        val message = saved ?: return@LaunchedEffect
        snackbar.showSnackbar(message)
        reports.doneShown()
    }
    ReportFlow(reports)
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Insights") },
                actions = {
                    // Starts on the month Spending shows: the one most often meant.
                    TextButton(onClick = { reports.start(spending.month.value) }) { Text("Save report") }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
        snackbarHost = { SnackbarHost(snackbar) },
    ) { padding ->
        Column(Modifier.padding(padding).fillMaxSize()) {
            val palette = MoneytrackTheme.palette
            // The current tab in ink with an ink rule under it, the others muted: oxblood is
            // for the mark being made, not for where you are.
            PrimaryTabRow(
                selectedTabIndex = tab.ordinal,
                containerColor = MaterialTheme.colorScheme.background,
                indicator = { TabRowDefaults.PrimaryIndicator(Modifier.tabIndicatorOffset(tab.ordinal), color = palette.ink) },
                divider = { HorizontalDivider(color = palette.rule) },
            ) {
                InsightsTab.entries.forEach { each ->
                    Tab(
                        selected = tab == each,
                        onClick = { tab = each },
                        selectedContentColor = palette.ink,
                        unselectedContentColor = palette.inkMuted,
                        text = { Text(each.title, style = MaterialTheme.typography.labelLarge) },
                    )
                }
            }
            when (tab) {
                InsightsTab.SPENDING -> SpendingTab(spending, onSeeTrends = { tab = InsightsTab.TRENDS })
                InsightsTab.TRENDS -> TrendsTab(
                    trends,
                    onSeeMonth = { month ->
                        spending.show(month)
                        tab = InsightsTab.SPENDING
                    },
                    onSeeForecast = { tab = InsightsTab.FORECAST },
                )
                InsightsTab.FORECAST -> ForecastTab(forecast)
            }
        }
    }
}

/** A section heading, marked as one for a screen reader. */
@Composable
internal fun SectionHeading(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        modifier = modifier.semantics { heading() },
    )
}

/** Muted running text under a heading. */
@Composable
internal fun Help(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MoneytrackTheme.palette.inkSecondary)
}

/** A [Report] that is not ready yet, or failed: what to show instead of its figures. */
@Composable
internal fun <T> ReportOr(report: Report<T>, onRetry: () -> Unit, ready: @Composable (T) -> Unit) {
    when (report) {
        Report.Loading -> Unit
        is Report.Failed -> Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
            Text(report.reason, style = MaterialTheme.typography.bodyLarge)
            OutlinedButton(onClick = onRetry) { Text("Try again") }
        }
        is Report.Ready -> ready(report.value)
    }
}

/** A choice of one among a few, as the platform's segmented buttons. */
@Composable
internal fun <T> Choice(options: List<T>, chosen: T, label: (T) -> String, onChoose: (T) -> Unit, modifier: Modifier = Modifier) {
    SingleChoiceSegmentedButtonRow(modifier.fillMaxWidth()) {
        options.forEachIndexed { index, option ->
            SegmentedButton(
                selected = option == chosen,
                onClick = { onChoose(option) },
                shape = SegmentedButtonDefaults.itemShape(index, options.size),
            ) { Text(label(option)) }
        }
    }
}

/**
 * A chart's figures as a table, folded away until asked for: the same numbers the chart
 * draws, for anyone who would rather read them.
 */
@Composable
internal fun FigureTable(headers: List<String>, rows: List<List<TableCell>>) {
    var isOpen by rememberSaveable { mutableStateOf(false) }
    Column {
        TextButton(onClick = { isOpen = !isOpen }) { Text(if (isOpen) "Hide the table" else "Show as a table") }
        if (!isOpen) return@Column
        Row(Modifier.fillMaxWidth().padding(vertical = Spacing.C1)) {
            headers.forEachIndexed { index, header ->
                Text(
                    header,
                    style = MaterialTheme.typography.labelMedium,
                    color = MoneytrackTheme.palette.inkSecondary,
                    modifier = Modifier.weight(if (index == 0) 1.4f else 1f),
                )
            }
        }
        HorizontalDivider(color = MoneytrackTheme.palette.ruleStrong)
        rows.forEach { cells ->
            Row(Modifier.fillMaxWidth().padding(vertical = Spacing.C2)) {
                cells.forEachIndexed { index, cell ->
                    Text(
                        cell.text,
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (cell.isShort) MoneytrackTheme.palette.grade else MoneytrackTheme.palette.ink,
                        modifier = Modifier.weight(if (index == 0) 1.4f else 1f),
                    )
                }
            }
            HorizontalDivider(color = MoneytrackTheme.palette.rule)
        }
    }
}

/** One cell of a [FigureTable]; [isShort] marks a figure below zero. */
internal data class TableCell(val text: String, val isShort: Boolean = false)
