package gh.moneytrack.app.inbox

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.ReportOr
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.CategoryChips
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.ThreadMark
import gh.moneytrack.app.ui.noteButton
import gh.moneytrack.app.ui.gutterDate
import gh.moneytrack.app.ui.kindFor
import gh.moneytrack.app.ui.ordered
import gh.moneytrack.app.ui.securityThread
import gh.moneytrack.app.ui.signedText
import java.time.Instant
import java.time.ZoneId
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.InboxLineDto
import uniffi.mt_ffi.InboxSuspectDto

/** The inbox: imported lines waiting to be accepted, matched or removed. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun InboxScreen(viewModel: InboxViewModel, onBack: () -> Unit) {
    val report by viewModel.report.collectAsStateWithLifecycle()
    val done by viewModel.done.collectAsStateWithLifecycle()
    val problem by viewModel.problem.collectAsStateWithLifecycle()
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Inbox") },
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
            done?.let { Text(it.sentence, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
            problem?.let { Problem(it) }
            ReportOr(report, viewModel::retry) { data ->
                val lines = data.inbox.lines
                if (lines.isEmpty()) {
                    Help("Nothing is waiting. Lines from an imported statement show here until you check them.")
                    return@ReportOr
                }
                Help("Lines from imported statements. Nothing goes into the ledger until you add it.")
                shownOf(data.inbox)?.let { Help(it) }
                val clear = lines.count(::isClear)
                if (clear > 0) {
                    Button(onClick = { viewModel.acceptClear(lines) }, enabled = !isBusy, colors = noteButton(), modifier = Modifier.fillMaxWidth().heightIn(min = Spacing.TARGET)) {
                        Text(if (clear == lines.size) "Add all $clear" else "Add the $clear with nothing to check")
                    }
                }
                lines.forEach { line ->
                    LineCard(viewModel, line, data, isBusy)
                }
            }
        }
    }
}

@Composable
private fun LineCard(viewModel: InboxViewModel, line: InboxLineDto, data: InboxData, isBusy: Boolean) {
    val palette = MoneytrackTheme.palette
    val chosen by viewModel.chosen.collectAsStateWithLifecycle()
    val rejecting by viewModel.rejecting.collectAsStateWithLifecycle()
    val zone = ZoneId.systemDefault()
    val candidate = line.candidate
    val byId = data.categories.associateBy { it.id }
    val choices = ordered(data.categories, kindFor(candidate.direction))
    // A waiting stub: plum wash with a dashed plum edge, until a person checks it.
    Column(
        Modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.medium)
            .background(palette.plumWash)
            .securityThread(ThreadMark.WAITING, palette)
            .padding(start = STUB_TEXT_X, end = Spacing.C3, top = Spacing.C3, bottom = Spacing.C3),
        verticalArrangement = Arrangement.spacedBy(Spacing.C2),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(candidate.label, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text(
                    listOfNotNull(
                        gutterDate(Instant.parse(candidate.bookedAt), zone),
                        candidate.accountId?.let(data.accountNames::get),
                        origin(line),
                    ).joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall,
                    color = palette.ink2,
                )
            }
            Text(
                signedText(candidate.amount, candidate.direction),
                style = MaterialTheme.typography.titleMedium,
                color = if (candidate.direction == Direction.IN) palette.income else palette.ink,
            )
        }
        if (choices.isNotEmpty()) {
            CategoryChips(choices, byId, chosenId = categoryFor(line, chosen), isEnabled = !isBusy, onChoose = { id -> viewModel.choose(line, id) })
        }
        line.suspects.forEach { suspect -> Suspect(suspect, line, data, isBusy, viewModel) }
        twinText(line).forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = palette.vermilion) }
        if (line.twins.isNotEmpty()) Help("Adding both would count it twice. Remove the copy you don't want.")
        if (rejecting == line.id) {
            Help("Remove this line? It won't come back if the file is imported again.")
            Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
                TextButton(onClick = { viewModel.askToReject(null) }) { Text("Keep it") }
                OutlinedButton(onClick = viewModel::reject, enabled = !isBusy, border = BorderStroke(1.dp, palette.plumEdge)) { Text("Remove it", color = palette.vermilion) }
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
                Spacer(Modifier.weight(1f))
                TextButton(onClick = { viewModel.askToReject(line.id) }, enabled = !isBusy) { Text("Remove…") }
                OutlinedButton(onClick = { viewModel.accept(line) }, enabled = !isBusy, border = BorderStroke(1.dp, palette.plumEdge)) { Text(if (line.suspects.isEmpty()) "Add" else "Add anyway") }
            }
        }
    }
}

/** A ledger row the line might already be, and the way to say it is. */
@Composable
private fun Suspect(suspect: InboxSuspectDto, line: InboxLineDto, data: InboxData, isBusy: Boolean, viewModel: InboxViewModel) {
    val row = suspect.transaction
    val zone = ZoneId.systemDefault()
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C1)) {
        Text(
            if (suspect.certain) "Already in the ledger, with the same bank reference:" else "Might already be in the ledger:",
            style = MaterialTheme.typography.bodySmall,
            color = MoneytrackTheme.palette.vermilion,
        )
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "${gutterDate(Instant.parse(row.bookedAt), zone)}  ${row.label}" + data.accountNames[row.accountId]?.let { " · $it" }.orEmpty(),
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.weight(1f),
            )
            Text(signedText(row.amount, row.direction), style = MaterialTheme.typography.bodySmall)
        }
        TextButton(onClick = { viewModel.merge(line, row.id) }, enabled = !isBusy) { Text("It's the same one") }
    }
}

/** Where a waiting stub's text starts, clear of its dashed edge. */
private val STUB_TEXT_X = 40.dp
