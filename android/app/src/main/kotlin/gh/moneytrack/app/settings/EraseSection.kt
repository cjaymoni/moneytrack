package gh.moneytrack.app.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.SectionHeading
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.reported
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Said under "Erase everything". */
const val ERASE_HELP =
    "Deletes every account, transaction, budget, category and rule on this phone, and the key that locked them. " +
        "Backups you've saved are not touched."

/** Said in the confirmation, after when the last backup was saved. */
const val ERASE_WARNING = "This can't be undone. Without a backup, what's on this phone is gone for good."

/** Said when the erase stopped part way. */
const val ERASE_FAILED = "Not everything was erased. Try again."

/**
 * Runs [erase], and returns what to tell the person if it failed, or null if it finished.
 * The detail of a failure goes to the log.
 */
suspend fun eraseOrSay(erase: suspend () -> Unit): String? = try {
    erase()
    null
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (failure: Exception) {
    reported(ERASE_FAILED, "erase everything", failure)
}

/**
 * Erasing everything, behind a confirmation that says when the last backup was saved.
 * [onErase] erases and, once it has, starts the app afresh, so nothing here runs after it.
 */
@Composable
fun EraseSection(lastBackup: Instant?, onErase: suspend () -> Unit) {
    var isAsking by remember { mutableStateOf(false) }
    var isErasing by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        SectionHeading("Erase everything")
        Help(ERASE_HELP)
        OutlinedButton(onClick = { isAsking = true }, enabled = !isErasing) {
            Text("Erase everything…", color = MaterialTheme.colorScheme.error)
        }
        problem?.let { Problem(it) }
    }
    if (!isAsking) return
    AlertDialog(
        onDismissRequest = { if (!isErasing) isAsking = false },
        title = { Text("Erase everything on this phone?") },
        text = { Text(lastBackupText(lastBackup, Instant.now(), ZoneId.systemDefault()) + " " + ERASE_WARNING) },
        confirmButton = {
            TextButton(
                onClick = {
                    isErasing = true
                    problem = null
                    scope.launch {
                        problem = eraseOrSay(onErase)
                        isErasing = false
                        isAsking = false
                    }
                },
                enabled = !isErasing,
            ) { Text("Erase everything", color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton(onClick = { isAsking = false }, enabled = !isErasing) { Text("Cancel") } },
    )
}
