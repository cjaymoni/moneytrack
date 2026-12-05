package gh.moneytrack.app.reports

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.insights.Choice
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.launchOr
import gh.moneytrack.app.ui.savingTo

/**
 * The report dialog and the system save dialog behind it. Shows nothing while no report is
 * being saved; [ReportViewModel.start] opens it.
 */
@Composable
fun ReportFlow(viewModel: ReportViewModel) {
    val step by viewModel.step.collectAsStateWithLifecycle()
    val choice by viewModel.choice.collectAsStateWithLifecycle()
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    val resolver = LocalContext.current.contentResolver

    // One launcher per format: the save dialog is told the file's type when it is made.
    val savers = ReportFormat.entries.associateWith { format ->
        rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(format.mimeType)) { uri ->
            if (uri == null) viewModel.saveCancelled() else viewModel.save(savingTo(resolver, uri, "a report"))
        }
    }
    // Survives a rotation, so the save dialog is not opened a second time over the first.
    var isSaveDialogOpen by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(step) {
        val ready = step as? ReportStep.ReadyToSave
        if (ready == null) {
            isSaveDialogOpen = false
        } else if (!isSaveDialogOpen) {
            isSaveDialogOpen = true
            savers.getValue(ready.format).launchOr(ready.fileName, viewModel::noFilePicker)
        }
    }

    val choosing = step as? ReportStep.Choosing ?: return
    AlertDialog(
        onDismissRequest = viewModel::cancel,
        title = { Text("Save a report") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
                Choice(PeriodKind.entries, choice.kind, PeriodKind::label, viewModel::chooseKind)
                PeriodStepper(choice, canGoLater = viewModel.canGoLater(), isBusy = isBusy, onEarlier = viewModel::earlier, onLater = viewModel::later)
                Choice(ReportFormat.entries, choice.format, ReportFormat::label, viewModel::chooseFormat)
                Help(choice.format.help)
                if (isBusy) Text("Making the report…", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
                choosing.problem?.let { Problem(it) }
            }
        },
        confirmButton = { TextButton(onClick = viewModel::make, enabled = !isBusy) { Text("Save…") } },
        dismissButton = { TextButton(onClick = viewModel::cancel, enabled = !isBusy) { Text("Cancel") } },
    )
}

/** The chosen month or year, with a step either side, drawn as the Spending tab's month is. */
@Composable
private fun PeriodStepper(choice: ReportChoice, canGoLater: Boolean, isBusy: Boolean, onEarlier: () -> Unit, onLater: () -> Unit) {
    val unit = choice.kind.label.lowercase()
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onEarlier, enabled = !isBusy && choice.canGoEarlier()) {
            Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Previous $unit")
        }
        Text(
            choice.period.title,
            style = MaterialTheme.typography.titleMedium,
            textAlign = TextAlign.Center,
            modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
        )
        IconButton(onClick = onLater, enabled = !isBusy && canGoLater) {
            Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Next $unit", modifier = Modifier.rotate(180f))
        }
    }
}
