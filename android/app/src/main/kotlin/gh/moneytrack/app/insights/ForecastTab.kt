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
    val zone = ZoneId.systemDefault()

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
        verticalArrangement = Arrangement.spacedBy(Spacing.C6),
    ) {
        Choice(FORECAST_WINDOWS, days, label = { "$it days" }, onChoose = viewModel::lookAhead)
        ReportOr(report, viewModel::retry) { (window, outlooks) ->
            if (outlooks.isEmpty()) {
                Help("Add an account to see its forecast.")
                return@ReportOr
            }
            outlooks.forEach { AccountForecast(it, window, zone) }
            Help(
                "Worked out from each account's balance now plus every planned transaction. " +
                    "Each account is shown on its own: money in one doesn't cover another until you move it.",
            )
        }
    }
}

@Composable
private fun AccountForecast(outlook: OutlookDto, days: Int, zone: ZoneId) {
    val palette = MoneytrackTheme.palette
    val currency = outlook.account.currency
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
        HorizontalDivider(color = palette.ruleStrong)
        Row {
            SectionHeading(outlook.account.name)
            Text(" · ${kindName(outlook.account.kind)}", style = MaterialTheme.typography.titleSmall, color = palette.inkMuted)
        }
        val said = verdict(outlook, days, zone)
        if (said.isWarning) {
            // The grade rule on the left marks it, as on the web; the live region says it.
            Row(Modifier.height(IntrinsicSize.Min)) {
                Box(Modifier.width(2.dp).fillMaxHeight().background(palette.grade))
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
            Text(lowPointLabel(outlook), style = MaterialTheme.typography.labelLarge, color = palette.inkSecondary)
            Text(
                "${balanceText(outlook.low)} $currency",
                style = MaterialTheme.typography.headlineSmall,
                color = if (isNegative(outlook.low)) palette.grade else palette.ink,
            )
            Text(lowPointDetail(outlook, zone), style = MaterialTheme.typography.bodySmall, color = palette.inkSecondary)
        }

        BalanceLine(outlook, zone)

        if (outlook.points.isEmpty()) {
            Help("Nothing planned in the next $days days. Add an entry with a later date to see where your balance is heading.")
        } else {
            Column {
                outlook.points.forEach { point ->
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
        Box(Modifier.width(2.dp).fillMaxHeight().background(if (isShortfall) palette.grade else palette.ground))
        Row(Modifier.padding(start = Spacing.C3, top = Spacing.C3, bottom = Spacing.C3)) {
            Text(
                gutterDate(bookedAt, zone),
                style = MaterialTheme.typography.labelMedium,
                color = palette.inkMuted,
                modifier = Modifier.width(56.dp).semantics { contentDescription = longDate(bookedAt, zone) },
            )
            Column(Modifier.weight(1f)) {
                Text(point.transaction.label, style = MaterialTheme.typography.bodyMedium, color = palette.inkFuture)
                if (isShortfall) {
                    Text("Goes below zero here", style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.SemiBold, color = palette.grade)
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
                    color = if (isNegative(point.balanceAfter)) palette.grade else palette.inkSecondary,
                    modifier = Modifier.semantics { contentDescription = "balance after ${balanceText(point.balanceAfter)}" },
                )
            }
        }
    }
}
