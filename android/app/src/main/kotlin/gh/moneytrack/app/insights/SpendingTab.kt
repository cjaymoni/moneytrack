package gh.moneytrack.app.insights

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Figure
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.balanceText
import gh.moneytrack.app.ui.isNegative
import gh.moneytrack.app.ui.monthName
import uniffi.mt_ffi.BreakdownDto
import uniffi.mt_ffi.LineDto
import uniffi.mt_ffi.SideDto

/** Spending by category: one month at a time, split by category, money in below. */
@Composable
fun SpendingTab(viewModel: SpendingViewModel, onSeeTrends: () -> Unit) {
    val month by viewModel.month.collectAsStateWithLifecycle()
    val report by viewModel.report.collectAsStateWithLifecycle()
    val chosenCurrency by viewModel.currency.collectAsStateWithLifecycle()

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
        verticalArrangement = Arrangement.spacedBy(Spacing.C4),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = viewModel::earlier) {
                Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Previous month")
            }
            Text(
                monthName(month),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
            )
            IconButton(onClick = viewModel::later, enabled = viewModel.canGoLater()) {
                Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Next month", modifier = Modifier.rotate(180f))
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Help("One month at a time, split by category.")
            TextButton(onClick = onSeeTrends) { Text("Compare months") }
        }

        ReportOr(report.about(month) { it.month }, viewModel::retry) { shown ->
            val breakdowns = shown.breakdowns
            if (breakdowns.isEmpty()) {
                Help("Add an account to see your spending.")
                return@ReportOr
            }
            val currencies = breakdowns.map { it.currency }
            val currency = chosenCurrency?.takeIf { it in currencies } ?: currencies.first()
            if (currencies.size > 1) {
                Choice(currencies, currency, label = { it }, onChoose = viewModel::chooseCurrency)
            }
            MonthSplit(breakdowns.first { it.currency == currency }, shown.month)
        }
    }
}

@Composable
private fun MonthSplit(breakdown: BreakdownDto, month: java.time.YearMonth) {
    val palette = MoneytrackTheme.palette
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
        Text("Money out", style = MaterialTheme.typography.labelLarge, color = palette.ink2)
        Figure(
            figure = balanceText(breakdown.spending.total),
            currency = breakdown.currency,
            style = MaterialTheme.typography.headlineMedium,
            color = palette.ink,
            currencyColor = palette.ink3,
            modifier = Modifier.semantics(mergeDescendants = true) {},
        )
        Row {
            Text("Money in ${balanceText(breakdown.income.total)} · Difference ", style = MaterialTheme.typography.bodyMedium, color = palette.ink2)
            Text(
                balanceText(breakdown.net),
                style = MaterialTheme.typography.bodyMedium,
                color = if (isNegative(breakdown.net)) palette.vermilion else palette.ink2,
            )
        }
    }
    if (breakdown.spending.lines.isEmpty() && breakdown.income.lines.isEmpty()) {
        Help("No transactions in ${monthName(month)}. Add some from the ledger, and they'll be split by category here.")
        return
    }
    if (breakdown.spending.lines.isNotEmpty()) SideList("Spending", breakdown.spending, palette.chartOut)
    if (breakdown.income.lines.isNotEmpty()) SideList("Income", breakdown.income, palette.chartIn)
    Help(
        "Moving money between your own accounts isn't counted as spending or income. " +
            "Entries with a later date are planned, and planned ones aren't counted here.",
    )
}

/** One side of the month: its total, then each category with its share. */
@Composable
private fun SideList(title: String, side: SideDto, fill: Color) {
    Column {
        Row(Modifier.fillMaxWidth().padding(vertical = Spacing.C2)) {
            SectionHeading(title, Modifier.weight(1f))
            Text(balanceText(side.total), style = MaterialTheme.typography.titleSmall)
        }
        HorizontalDivider(color = MoneytrackTheme.palette.ruleStrong)
        side.lines.forEach { line ->
            CategoryLine(line, fill)
            HorizontalDivider(color = MoneytrackTheme.palette.rule)
        }
    }
}

@Composable
private fun CategoryLine(line: LineDto, fill: Color) {
    val palette = MoneytrackTheme.palette
    Column(Modifier.padding(vertical = Spacing.C3), verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
        ShareRow(
            name = line.name ?: "No category",
            isUnnamed = line.categoryId == null,
            share = line.share.label,
            amount = balanceText(line.total),
            isChild = false,
        )
        ShareBar(line.share.basisPoints, fill, SHARE_BAR_THIN)
        // A parent's own filings show beside its children, so the children add up to it.
        val parts = buildList {
            line.children.forEach { add(Triple(it.name, it.share, it.total)) }
            if (line.children.isNotEmpty() && line.own.minorUnits != 0L) add(Triple("${line.name}, other", line.ownShare, line.own))
        }
        parts.forEach { (name, share, total) ->
            Column(Modifier.padding(start = Spacing.C4, top = Spacing.C2), verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
                ShareRow(name = name, isUnnamed = false, share = share.label, amount = balanceText(total), isChild = true)
                ShareBar(share.basisPoints, fill, SHARE_BAR_CHILD)
            }
        }
    }
}

@Composable
private fun ShareRow(name: String, isUnnamed: Boolean, share: String, amount: String, isChild: Boolean) {
    val palette = MoneytrackTheme.palette
    val style = if (isChild) MaterialTheme.typography.bodySmall else MaterialTheme.typography.bodyMedium
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(name, style = style, color = if (isUnnamed) palette.ink3 else palette.ink, modifier = Modifier.weight(1f))
        Text(share, style = MaterialTheme.typography.labelSmall, color = palette.ink3, modifier = Modifier.padding(end = Spacing.C3))
        Text(amount, style = style, fontWeight = FontWeight.SemiBold)
    }
}
