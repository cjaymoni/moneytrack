package gh.moneytrack.app.settings

import android.content.ContentResolver
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.SecureFlagPolicy
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.SectionHeading
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.sharing.waitingText
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.launchOr
import gh.moneytrack.app.ui.savingTo
import java.io.IOException
import java.time.Instant
import java.time.ZoneId

/** Said under "Backups", so it is clear where a backup goes and that nothing goes anywhere by itself. */
const val BACKUPS_HELP =
    "A backup is one file, locked with a passphrase you choose. Save it on this phone or in your Google Drive, " +
        "and restore from it on this phone or a new one."

/** Said before a restore replaces everything. */
const val RESTORE_WARNING = "Everything on this phone now will be replaced by what's in the backup. This can't be undone."

/**
 * Backing up and restoring, through the system's own save and open dialogs. [isSyncRunning]
 * says a shared-ledger sync holds the ledger, which a restore waits for.
 */
@Composable
fun BackupSection(viewModel: BackupViewModel, isSyncRunning: Boolean) {
    val step by viewModel.step.collectAsStateWithLifecycle()
    val lastBackup by viewModel.lastBackup.collectAsStateWithLifecycle()
    val done by viewModel.done.collectAsStateWithLifecycle()
    val problem by viewModel.problem.collectAsStateWithLifecycle()
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    val resolver = LocalContext.current.contentResolver
    val zone = ZoneId.systemDefault()

    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(BACKUP_MIME_TYPE)) { uri ->
        if (uri == null) viewModel.cancel() else viewModel.save(savingTo(resolver, uri, "a backup"))
    }
    val opener = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let { viewModel.picked(pickedFrom(resolver, it)) }
    }
    // Survives a rotation, so the save dialog is not opened a second time over the first.
    var isSaveDialogOpen by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(step) {
        val ready = step as? BackupStep.ReadyToSave
        if (ready == null) {
            isSaveDialogOpen = false
        } else if (!isSaveDialogOpen) {
            isSaveDialogOpen = true
            saver.launchOr(ready.fileName, viewModel::noFilePicker)
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        SectionHeading("Backups")
        Help(BACKUPS_HELP)
        Help(lastBackupText(lastBackup, Instant.now(), zone))
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.C2)) {
            OutlinedButton(onClick = viewModel::startBackup, enabled = !isBusy) { Text("Back up now") }
            // Any type: a file copied through Drive or a chat app often loses the one it was saved with.
            OutlinedButton(onClick = { opener.launchOr(arrayOf("*/*"), viewModel::noFilePicker) }, enabled = !isBusy) { Text("Restore…") }
        }
        done?.let { Text(it, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
        problem?.let { Problem(it) }
    }

    when (val shown = step) {
        is BackupStep.ChoosingPassphrase -> PassphraseDialog(
            title = "Choose a passphrase",
            isNew = true,
            fewest = viewModel.fewestCharacters,
            problem = shown.problem,
            isBusy = isBusy,
            confirmLabel = "Back up",
            onConfirm = viewModel::backUp,
            onDismiss = viewModel::cancel,
        )
        is BackupStep.Unlocking -> PassphraseDialog(
            title = "Enter the backup's passphrase",
            isNew = false,
            fewest = viewModel.fewestCharacters,
            problem = shown.problem,
            isBusy = isBusy,
            confirmLabel = "Open",
            onConfirm = { passphrase, _ -> viewModel.unlock(passphrase) },
            onDismiss = viewModel::cancel,
        )
        is BackupStep.Confirming -> AlertDialog(
            onDismissRequest = viewModel::cancel,
            title = { Text("Replace everything on this phone?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                    Text(backupSummaryText(shown.summary, zone))
                    Text(RESTORE_WARNING)
                    waitingText(isBusy, isSyncRunning)?.let { Text(it, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
                }
            },
            confirmButton = {
                TextButton(onClick = viewModel::restore, enabled = !isBusy) {
                    Text("Replace everything", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = viewModel::cancel, enabled = !isBusy) { Text("Cancel") } },
        )
        is BackupStep.ConfirmingShare -> AlertDialog(
            onDismissRequest = viewModel::cancel,
            title = { Text("Share what's in this backup?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                    Text(shareWarning(shown.rows))
                    Text(RESTORE_WARNING)
                    waitingText(isBusy, isSyncRunning)?.let { Text(it, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
                }
            },
            confirmButton = {
                TextButton(onClick = viewModel::restoreSharing, enabled = !isBusy) {
                    Text("Restore and share", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = viewModel::cancel, enabled = !isBusy) { Text("Cancel") } },
        )
        BackupStep.Idle, is BackupStep.ReadyToSave -> Unit
    }
}

/**
 * Asks for a passphrase: twice for a new backup, once to open one.
 *
 * Held with [remember], not `rememberSaveable`: saved state is written into a bundle the
 * system may keep on disk, and a passphrase belongs nowhere but in memory.
 */
@Composable
private fun PassphraseDialog(
    title: String,
    isNew: Boolean,
    fewest: Int,
    problem: String?,
    isBusy: Boolean,
    confirmLabel: String,
    onConfirm: (passphrase: String, confirmation: String) -> Unit,
    onDismiss: () -> Unit,
) {
    var passphrase by remember { mutableStateOf("") }
    var confirmation by remember { mutableStateOf("") }
    var isShown by remember { mutableStateOf(false) }
    val hiding = if (isShown) VisualTransformation.None else PasswordVisualTransformation()
    val keyboard = KeyboardOptions(keyboardType = KeyboardType.Password)
    val showToggle = @Composable { TextButton(onClick = { isShown = !isShown }) { Text(if (isShown) "Hide" else "Show") } }
    AlertDialog(
        onDismissRequest = onDismiss,
        // Kept out of screenshots and the recent-apps picture while a passphrase may show.
        properties = DialogProperties(securePolicy = SecureFlagPolicy.SecureOn),
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                if (isNew) Text("At least $fewest characters. $PASSPHRASE_WARNING")
                OutlinedTextField(
                    passphrase, { passphrase = it },
                    label = { Text("Passphrase") }, singleLine = true,
                    visualTransformation = hiding, keyboardOptions = keyboard, trailingIcon = showToggle,
                )
                if (isNew) {
                    OutlinedTextField(
                        confirmation, { confirmation = it },
                        label = { Text("Type it again") }, singleLine = true,
                        visualTransformation = hiding, keyboardOptions = keyboard,
                    )
                }
                problem?.let { Problem(it) }
            }
        },
        confirmButton = { TextButton(onClick = { onConfirm(passphrase, confirmation) }, enabled = !isBusy) { Text(confirmLabel) } },
        dismissButton = { TextButton(onClick = onDismiss, enabled = !isBusy) { Text("Cancel") } },
    )
}

private fun pickedFrom(resolver: ContentResolver, uri: Uri) = PickedBackup { to ->
    val stream = resolver.openInputStream(uri) ?: throw IOException("the provider gave no stream for the picked file")
    stream.use { input -> to.outputStream().use { copyCapped(input, it) } }
}
