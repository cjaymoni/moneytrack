package gh.moneytrack.app.insights

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Switch
import androidx.compose.ui.Alignment
import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Figure
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.balanceText
import gh.moneytrack.app.ui.gutterDate
import gh.moneytrack.app.ui.isNegative
import gh.moneytrack.app.ui.kindName
import gh.moneytrack.app.ui.longDate
import gh.moneytrack.app.ui.signedText
import java.time.Instant
import java.time.ZoneId
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.OutlookDto
import uniffi.mt_ffi.OutlookPointDto

/** Each account's balance over the weeks ahead, and the planned row that runs it short. */
@Composable
fun ForecastTab(viewModel: ForecastViewModel) {
    val days by viewModel.days.collectAsStateWithLifecycle()
    val report by viewModel.report.collectAsStateWithLifecycle()
    val zone = viewModel.zone

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
        verticalArrangement = Arrangement.spacedBy(Spacing.C6),
    ) {
        Choice(FORECAST_WINDOWS, days, label = { "$it days" }, onChoose = viewModel::lookAhead)
        ReportOr(report, viewModel::retry) { forecast ->
            if (forecast.outlooks.isEmpty()) {
                Help("Add an account to see its forecast.")
                return@ReportOr
            }
            WhatIfSection(forecast, viewModel::setWhatIf)
            forecast.outlooks.forEach { AccountForecast(it, forecast.days, forecast.plannedIds, zone) }
            Help(
                "Worked out from each account's balance now plus every planned transaction. " +
                    "Each account is shown on its own: money in one doesn't cover another until you move it.",
            )
        }
    }
}

/**
 * The what-if switches, under a plain heading. Switching one on redraws every account below;
 * nothing in the ledger changes. Left out when the ledger has nothing to suggest.
 */
@Composable
private fun WhatIfSection(forecast: Forecast, onSwitch: (String, Boolean) -> Unit) {
    if (forecast.whatIfs.isEmpty()) return
    val palette = MoneytrackTheme.palette
    Column {
        SectionHeading("What if")
        forecast.whatIfs.forEach { line ->
            val isOn = line.id in forecast.applied
            HorizontalDivider(color = palette.rule)
            // The whole row is the target, so the switch is not a 48dp island at the edge.
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = Spacing.TARGET)
                    .toggleable(value = isOn, role = Role.Switch, onValueChange = { onSwitch(line.id, it) })
                    .padding(vertical = Spacing.C3),
            ) {
                Column(Modifier.weight(1f).padding(end = Spacing.C4)) {
                    Text(line.title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
                    Text(line.sub, style = MaterialTheme.typography.bodyMedium, color = palette.ink3)
                }
                // On, the track takes the theme's action colour: note green, or primary in the dark.
                Switch(checked = isOn, onCheckedChange = null)
            }
        }
        forecast.whatIfNotice?.let { notice ->
            Text(
                notice,
                style = MaterialTheme.typography.bodyMedium,
                color = palette.vermilion,
                modifier = Modifier.padding(top = Spacing.C2).semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        Text(
            "What-ifs only change this view. Nothing in your ledger moves.",
            style = MaterialTheme.typography.bodySmall,
            color = palette.ink3,
            modifier = Modifier.padding(top = Spacing.C2),
        )
    }
}

@Composable
private fun AccountForecast(outlook: OutlookDto, days: Int, plannedIds: Set<String>, zone: ZoneId) {
    val palette = MoneytrackTheme.palette
    val currency = outlook.account.currency
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
        HorizontalDivider(color = palette.ruleStrong)
        Row {
            SectionHeading(outlook.account.name)
            Text(" · ${kindName(outlook.account.kind)}", style = MaterialTheme.typography.titleSmall, color = palette.ink3)
        }
        val said = verdict(outlook, days, zone)
        if (said.isWarning) {
            // The vermilion rule on the left marks it; the live region says it.
            Row(Modifier.height(IntrinsicSize.Min)) {
                Box(Modifier.width(2.dp).fillMaxHeight().background(palette.vermilion))
                Text(
                    said.text,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.padding(start = Spacing.C3).semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
        } else {
            Text(said.text, style = MaterialTheme.typography.bodyMedium)
        }

        Column(verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
            Text(lowPointLabel(outlook), style = MaterialTheme.typography.labelLarge, color = palette.ink2)
            Figure(
                figure = balanceText(outlook.low),
                currency = currency,
                style = MaterialTheme.typography.headlineMedium,
                color = if (isNegative(outlook.low)) palette.vermilion else palette.ink,
                currencyColor = palette.ink3,
                modifier = Modifier.semantics(mergeDescendants = true) {},
            )
            Text(lowPointDetail(outlook, zone), style = MaterialTheme.typography.bodySmall, color = palette.ink2)
        }

        BalanceLine(outlook, zone)

        // Rows a what-if added, such as a day's spending less, move the line but are not plans.
        val planned = outlook.points.filter { it.transaction.id in plannedIds }
        if (planned.isEmpty()) {
            Help("Nothing planned in the next $days days. Add an entry with a later date to see where your balance is heading.")
        } else {
            Column {
                planned.forEach { point ->
                    PlannedRow(point, isShortfall = point.transaction.id == outlook.shortfallTransactionId, zone = zone)
                    HorizontalDivider(color = palette.rule)
                }
            }
        }
    }
}

@Composable
private fun PlannedRow(point: OutlookPointDto, isShortfall: Boolean, zone: ZoneId) {
    val palette = MoneytrackTheme.palette
    val bookedAt = Instant.parse(point.transaction.bookedAt)
    val isIncome = point.transaction.direction == Direction.IN
    Row(
        Modifier
            .fillMaxWidth()
            .height(IntrinsicSize.Min)
            .semantics(mergeDescendants = true) {},
    ) {
        Box(Modifier.width(2.dp).fillMaxHeight().background(if (isShortfall) palette.vermilion else palette.paper))
        Row(Modifier.padding(start = Spacing.C3, top = Spacing.C3, bottom = Spacing.C3)) {
            Text(
                gutterDate(bookedAt, zone),
                style = MaterialTheme.typography.labelMedium,
                color = palette.ink3,
                modifier = Modifier.width(56.dp).semantics { contentDescription = longDate(bookedAt, zone) },
            )
            Column(Modifier.weight(1f)) {
                Text(point.transaction.label, style = MaterialTheme.typography.bodyMedium, color = palette.inkFuture)
                if (isShortfall) {
                    Text("Goes below zero here", style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.SemiBold, color = palette.vermilion)
                }
            }
            Column(horizontalAlignment = androidx.compose.ui.Alignment.End) {
                Text(
                    signedText(point.transaction.amount, point.transaction.direction),
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (isIncome) palette.income else palette.inkFuture,
                )
                Text(
                    balanceText(point.balanceAfter),
                    style = MaterialTheme.typography.bodySmall,
                    color = if (isNegative(point.balanceAfter)) palette.vermilion else palette.ink2,
                    modifier = Modifier.semantics { contentDescription = "balance after ${balanceText(point.balanceAfter)}" },
                )
            }
        }
    }
}
