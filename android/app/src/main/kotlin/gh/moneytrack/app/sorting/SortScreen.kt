package gh.moneytrack.app.sorting

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.ReportOr
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.CategoryChips
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.fullName
import gh.moneytrack.app.ui.gutterDate
import gh.moneytrack.app.ui.kindFor
import gh.moneytrack.app.ui.ordered
import gh.moneytrack.app.ui.signedText
import java.time.Instant
import java.time.ZoneId
import uniffi.mt_ffi.Direction

/** How many of a group's rows show before "and N earlier". */
private const val ROWS_SHOWN = 4

/** Sort into categories: rows filed under nothing, a payee at a time. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SortScreen(viewModel: SortViewModel, onBack: () -> Unit) {
    val report by viewModel.report.collectAsStateWithLifecycle()
    val filed by viewModel.filed.collectAsStateWithLifecycle()
    val problem by viewModel.problem.collectAsStateWithLifecycle()
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Sort into categories") },
                navigationIcon = {
                    IconButton(onClick = onBack) { Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Back") }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C5),
        ) {
            Help("Transactions with no category, grouped by who they were with. Pick a category to file the whole group at once.")
            filed?.let { last ->
                Column(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                    Text("Filed ${last.count} from ${last.payee} under ${last.categoryName}.", style = MaterialTheme.typography.bodyMedium)
                    TextButton(onClick = viewModel::undo, enabled = !isBusy) { Text("Undo") }
                }
            }
            problem?.let { Problem(it) }
            ReportOr(report, viewModel::retry) { data ->
                if (data.groups.isEmpty()) {
                    Help("Everything has a category.")
                    return@ReportOr
                }
                data.groups.forEach { group ->
                    GroupCard(viewModel, group, data, isBusy)
                    HorizontalDivider(color = MoneytrackTheme.palette.rule)
                }
            }
        }
    }
}

@Composable
private fun GroupCard(viewModel: SortViewModel, group: PayeeGroup, data: SortData, isBusy: Boolean) {
    val palette = MoneytrackTheme.palette
    val forgetting by viewModel.forgetting.collectAsStateWithLifecycle()
    val zone = ZoneId.systemDefault()
    val byId = data.categories.associateBy { it.id }
    val choices = ordered(data.categories, kindFor(group.direction))
    val remember = group.key !in forgetting
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        Text(group.payee, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
        Text(groupSummary(group), style = MaterialTheme.typography.bodySmall, color = palette.inkSecondary)
        group.rows.take(ROWS_SHOWN).forEach { row ->
            Row {
                Text(
                    "${gutterDate(Instant.parse(row.bookedAt), zone)}  ${row.label}" + data.accountNames[row.accountId]?.let { " · $it" }.orEmpty(),
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.inkSecondary,
                    modifier = Modifier.weight(1f),
                )
                Text(signedText(row.amount, row.direction), style = MaterialTheme.typography.bodySmall)
            }
        }
        if (group.rows.size > ROWS_SHOWN) {
            Text("and ${group.rows.size - ROWS_SHOWN} earlier", style = MaterialTheme.typography.bodySmall, color = palette.inkMuted)
        }
        if (choices.isEmpty()) {
            Help(if (group.direction == Direction.OUT) "No spending categories yet." else "No income categories yet.")
        } else {
            CategoryChips(choices, byId, chosenId = null, isEnabled = !isBusy, onChoose = { id ->
                byId[id]?.let { category -> viewModel.file(group, category, fullName(category, byId)) }
            })
        }
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = Spacing.TARGET)
                .toggleable(value = remember, role = Role.Checkbox, onValueChange = { viewModel.setRemember(group, it) }),
        ) {
            Checkbox(checked = remember, onCheckedChange = null)
            Text("File future transactions from ${group.payee} the same way", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(start = Spacing.C2))
        }
    }
}
