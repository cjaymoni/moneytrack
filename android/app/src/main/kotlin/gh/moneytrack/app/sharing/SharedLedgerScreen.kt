package gh.moneytrack.app.sharing

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.SecureFlagPolicy
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.google.mlkit.common.MlKitException
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.codescanner.GmsBarcodeScannerOptions
import com.google.mlkit.vision.codescanner.GmsBarcodeScanning
import gh.moneytrack.app.R
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.SectionHeading
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.settings.GoogleSettings
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.launchOr
import gh.moneytrack.app.ui.logFailure
import gh.moneytrack.app.ui.noteButton
import java.io.File
import java.io.IOException
import java.time.ZoneId

/** Said on the screen before this phone shares its ledger. */
const val SHARING_HELP =
    "Share this ledger with someone, or between your own phones, through a folder in your Google Drive. " +
        "Everything is locked before it leaves this phone, so Google can't read it."

/** The FileProvider authority, as the manifest declares it. */
private const val FILES_AUTHORITY_SUFFIX = ".files"

/** The shared ledger: start or join one, invite, see how syncing goes, leave. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SharedLedgerScreen(viewModel: SharingViewModel, google: GoogleSettings?, onBack: () -> Unit) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    val step by viewModel.step.collectAsStateWithLifecycle()
    val picking = step as? SharingStep.Picking
    if (picking != null && google != null) {
        PickerScreen(picking, google, onAnswer = viewModel::pickerAnswered, onClose = viewModel::pickerClosed)
        return
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Shared ledger") },
                navigationIcon = {
                    IconButton(onClick = onBack) { Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Back") }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C4),
        ) {
            when (val shown = state) {
                SharingState.Loading -> Unit
                SharingState.NotSetUp -> Help(SHARING_NOT_SET_UP)
                SharingState.NotShared -> NotShared(viewModel)
                is SharingState.Shared -> Shared(viewModel, shown)
                is SharingState.Unreadable -> {
                    Problem(shown.problem)
                    OutlinedButton(onClick = viewModel::refresh) { Text("Try again") }
                }
            }
            Messages(viewModel)
        }
    }
    Steps(viewModel, step)
}

@Composable
private fun NotShared(viewModel: SharingViewModel) {
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    Help(SHARING_HELP)
    Button(onClick = viewModel::start, enabled = !isBusy, colors = noteButton()) { Text("Start a shared ledger") }
    OutlinedButton(onClick = viewModel::startJoin, enabled = !isBusy) { Text("Join a shared ledger") }
}

@Composable
private fun Shared(viewModel: SharingViewModel, shared: SharingState.Shared) {
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    val status by viewModel.syncStatus.collectAsStateWithLifecycle()
    val zone = ZoneId.systemDefault()
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        SectionHeading("This phone")
        sharedLedgerText(shared.ledger).forEach { Help(it) }
    }
    if (status.needsSignIn) {
        Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
            Problem(SIGN_IN_AGAIN)
            Button(onClick = viewModel::syncNow, enabled = !status.isRunning, colors = noteButton()) { Text("Sign in to Google") }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        SectionHeading("Syncing")
        Help(if (status.isRunning) "Syncing…" else lastSyncText(status.last, zone))
        status.last?.said?.forEach { Help(it) }
        status.problem?.let { Problem(it) }
        if (status.offersPickAgain && shared.isPicked) PickAgainButton(viewModel, isBusy)
        OutlinedButton(onClick = viewModel::syncNow, enabled = shared.isPicked && !status.isRunning) { Text("Sync now") }
        if (!shared.isPicked) {
            Help("$PICK_FILES_FIRST Select every one of the shared ledger's files in Google Drive so this phone can reach them.")
            Button(onClick = viewModel::pickFiles, enabled = !isBusy, colors = noteButton()) { Text("Pick the shared files") }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        SectionHeading("Inviting")
        Help("Each new phone needs an invitation. Show it the code, or send it a file and tell them the words.")
        OutlinedButton(onClick = viewModel::invite, enabled = !isBusy) { Text("Invite someone") }
        OutlinedButton(onClick = viewModel::askEmail, enabled = !isBusy) { Text("Share the folder with another Google account") }
        if (shared.isPicked) {
            TextButton(onClick = viewModel::pickFiles, enabled = !isBusy) { Text("Pick the shared files again") }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        SectionHeading("Leaving")
        OutlinedButton(onClick = viewModel::askLeave, enabled = !isBusy) {
            Text("Leave the shared ledger", color = MaterialTheme.colorScheme.error)
        }
    }
}

@Composable
private fun Messages(viewModel: SharingViewModel) {
    val done by viewModel.done.collectAsStateWithLifecycle()
    val problem by viewModel.problem.collectAsStateWithLifecycle()
    val offersPickAgain by viewModel.offersPickAgain.collectAsStateWithLifecycle()
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    done?.let { Text(it, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
    problem?.let { Problem(it) }
    if (offersPickAgain) PickAgainButton(viewModel, isBusy)
}

/** Offered beside a failure that picking the files again may cure: NoAccess, Missing. */
@Composable
private fun PickAgainButton(viewModel: SharingViewModel, isBusy: Boolean) {
    Button(onClick = viewModel::pickFiles, enabled = !isBusy, colors = noteButton()) { Text("Pick the shared files again") }
}

/** The dialogs each step of a flow shows. */
@Composable
private fun Steps(viewModel: SharingViewModel, step: SharingStep) {
    val isBusy by viewModel.isBusy.collectAsStateWithLifecycle()
    val syncStatus by viewModel.syncStatus.collectAsStateWithLifecycle()
    when (step) {
        is SharingStep.AskingEmail -> EmailDialog(step, isBusy, onShare = viewModel::shareWith, onSkip = viewModel::skipEmail, onDismiss = viewModel::cancel)
        is SharingStep.ShowingCode -> CodeDialog(step.code, onCantScan = viewModel::cantScan, isBusy = isBusy, onClose = viewModel::closeInvitation)
        is SharingStep.ShowingPassphrase -> PassphraseShownDialog(step, onNoShareSheet = viewModel::noShareSheet, onClose = viewModel::closeInvitation)
        SharingStep.ChoosingJoin -> JoinDialog(viewModel, isBusy)
        is SharingStep.TypingPassphrase -> PassphraseTypingDialog(step, viewModel.passphraseWords, isBusy, onJoin = viewModel::enterPassphrase, onDismiss = viewModel::cancel)
        is SharingStep.TooFewPicked -> AlertDialog(
            onDismissRequest = viewModel::cancel,
            title = { Text("Select every file") },
            text = { Text("You selected ${step.picked} of ${step.needed}. $PICK_EVERY_FILE") },
            confirmButton = { TextButton(onClick = viewModel::pickFiles, enabled = !isBusy) { Text("Open it again") } },
            dismissButton = { TextButton(onClick = viewModel::cancel) { Text("Later") } },
        )
        SharingStep.ConfirmingLeave -> AlertDialog(
            onDismissRequest = viewModel::cancel,
            title = { Text("Leave the shared ledger?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                    Text(LEAVING_KEEPS_EVERYTHING)
                    // Leaving waits for a running sync, which holds the ledger until it ends.
                    waitingText(isBusy, syncStatus.isRunning)?.let {
                        Text(it, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = viewModel::leave, enabled = !isBusy) { Text("Leave", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = viewModel::cancel, enabled = !isBusy) { Text("Cancel") } },
        )
        SharingStep.Idle, is SharingStep.Picking -> Unit
    }
}

@Composable
private fun EmailDialog(asking: SharingStep.AskingEmail, isBusy: Boolean, onShare: (String) -> Unit, onSkip: () -> Unit, onDismiss: () -> Unit) {
    var email by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Who are you sharing with?") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                Text("Their Google account's email address. Google tells them the folder is shared with them.")
                OutlinedTextField(
                    email, { email = it },
                    label = { Text("Email address") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, imeAction = ImeAction.Done, autoCorrectEnabled = false),
                )
                asking.problem?.let { Problem(it) }
            }
        },
        confirmButton = { TextButton(onClick = { onShare(email) }, enabled = !isBusy) { Text("Share") } },
        dismissButton = {
            TextButton(onClick = onSkip, enabled = !isBusy) { Text(if (asking.isFounding) "Skip — it's my own account" else "Cancel") }
        },
    )
}

/** The invitation as a QR code, kept out of screenshots and the recent-apps picture. */
@Composable
private fun CodeDialog(code: String, onCantScan: () -> Unit, isBusy: Boolean, onClose: () -> Unit) {
    val matrix = remember(code) { invitationQr(code) }
    AlertDialog(
        onDismissRequest = onClose,
        properties = DialogProperties(securePolicy = SecureFlagPolicy.SecureOn),
        title = { Text("Scan this on the other phone") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2), horizontalAlignment = Alignment.CenterHorizontally) {
                Text("In Moneytrack on the other phone, open Settings, Shared ledger, Join, and scan this code. It holds the key to your shared ledger, so show it only to them.")
                // Dark on white whatever the theme: scanners read it most reliably that way.
                Canvas(
                    Modifier.size(QR_SIZE).background(Color.White).semantics { contentDescription = "Invitation QR code" },
                ) {
                    val cell = size.width / matrix.width
                    for (y in 0 until matrix.height) {
                        for (x in 0 until matrix.width) {
                            if (matrix[x, y]) drawRect(Color.Black, Offset(x * cell, y * cell), Size(cell, cell))
                        }
                    }
                }
                TextButton(onClick = onCantScan, enabled = !isBusy) { Text("Can't scan?") }
            }
        },
        confirmButton = { TextButton(onClick = onClose) { Text("Done") } },
    )
}

private val QR_SIZE = 264.dp

/** The words that open the sealed invitation, large, with the button that sends the file. */
@Composable
private fun PassphraseShownDialog(shown: SharingStep.ShowingPassphrase, onNoShareSheet: () -> Unit, onClose: () -> Unit) {
    val context = LocalContext.current
    AlertDialog(
        onDismissRequest = onClose,
        properties = DialogProperties(securePolicy = SecureFlagPolicy.SecureOn),
        title = { Text("Send the file, say the words") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3)) {
                Text("Send them the invitation file. On their phone, they open it in Moneytrack's Join and type these words:")
                Text(
                    shown.passphrase,
                    style = MaterialTheme.typography.titleLarge,
                    fontFamily = FontFamily.Monospace,
                    modifier = Modifier.fillMaxWidth(),
                )
                Text(PASSPHRASE_IN_PERSON, color = MaterialTheme.colorScheme.error)
                Button(onClick = { if (!shareFile(context, shown.file)) onNoShareSheet() }, colors = noteButton()) { Text("Send the invitation file") }
            }
        },
        confirmButton = { TextButton(onClick = onClose) { Text("Done") } },
    )
}

@Composable
private fun JoinDialog(viewModel: SharingViewModel, isBusy: Boolean) {
    // Shown here as well as behind: the dialog covers the screen's own line.
    val problem by viewModel.problem.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val resolver = context.contentResolver
    val opener = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let { viewModel.invitationPicked(readingFrom(resolver, it)) }
    }
    AlertDialog(
        onDismissRequest = viewModel::cancel,
        title = { Text("Join a shared ledger") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                Text(JOINING_SHARES_EVERYTHING)
                Text("Scan the code on their phone, or open the invitation file they sent you.")
                Button(onClick = { scanCode(context, viewModel::scanned, viewModel::scanFailed) }, enabled = !isBusy, colors = noteButton()) {
                    Text("Scan a code")
                }
                // Any type: a file sent through a chat app often loses the one it was sent with.
                OutlinedButton(onClick = { opener.launchOr(arrayOf("*/*"), viewModel::noFilePicker) }, enabled = !isBusy) {
                    Text("Open an invitation file")
                }
                problem?.let { Problem(it) }
            }
        },
        confirmButton = { TextButton(onClick = viewModel::cancel, enabled = !isBusy) { Text("Cancel") } },
    )
}

/**
 * Asks for the words that open an invitation file. Held with [remember], not
 * `rememberSaveable`: saved state can be written to disk, and a passphrase belongs in memory.
 * Autocorrect and suggestions are off, since they swap whole words.
 */
@Composable
private fun PassphraseTypingDialog(typing: SharingStep.TypingPassphrase, words: Int, isBusy: Boolean, onJoin: (String) -> Unit, onDismiss: () -> Unit) {
    var passphrase by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(securePolicy = SecureFlagPolicy.SecureOn),
        title = { Text("Type the words") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                Text("The $words words they told you, in order.")
                OutlinedTextField(
                    passphrase, { passphrase = it },
                    label = { Text("Passphrase") },
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.None,
                        autoCorrectEnabled = false,
                        // A password keyboard is the one that reliably offers no suggestions.
                        keyboardType = KeyboardType.Password,
                        imeAction = ImeAction.Done,
                    ),
                )
                val hint = passphraseTypingText(passphrase, words)
                if (isTooManyWords(passphrase, words)) Problem(hint) else Text(hint, style = MaterialTheme.typography.bodySmall)
                typing.problem?.let { Problem(it) }
            }
        },
        confirmButton = { TextButton(onClick = { onJoin(passphrase) }, enabled = !isBusy) { Text(if (isBusy) "Opening…" else "Join") } },
        dismissButton = { TextButton(onClick = onDismiss, enabled = !isBusy) { Text("Cancel") } },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PickerScreen(picking: SharingStep.Picking, google: GoogleSettings, onAnswer: (String) -> Unit, onClose: () -> Unit) {
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Pick the shared files") },
                navigationIcon = {
                    IconButton(onClick = onClose) { Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Close") }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        PickerView(
            token = picking.token,
            apiKey = google.pickerApiKey,
            appId = google.projectNumber,
            slotIds = picking.slotIds,
            onAnswer = onAnswer,
            modifier = Modifier.padding(padding).fillMaxSize(),
        )
    }
}

/** Opens Google's code scanner, which needs no camera permission: Play services owns the camera. */
private fun scanCode(context: Context, onCode: (String) -> Unit, onFailure: (Exception) -> Unit) {
    val options = GmsBarcodeScannerOptions.Builder().setBarcodeFormats(Barcode.FORMAT_QR_CODE).build()
    GmsBarcodeScanning.getClient(context, options).startScan()
        .addOnSuccessListener { code ->
            code.rawValue?.let(onCode) ?: onFailure(IllegalStateException("the scanned code held no text"))
        }
        // Closing the scanner is reported as a failure on some phones; it is not one.
        .addOnFailureListener { failure -> if (!isScanCancelled(failure)) onFailure(failure) }
}

private fun isScanCancelled(failure: Exception) =
    (failure as? MlKitException)?.errorCode == MlKitException.CODE_SCANNER_CANCELLED

/** Sends [file] through the system share sheet; false if the phone has nothing to send it with. */
private fun shareFile(context: Context, file: File): Boolean {
    val uri = FileProvider.getUriForFile(context, context.packageName + FILES_AUTHORITY_SUFFIX, file)
    val send = Intent(Intent.ACTION_SEND)
        .setType(INVITATION_MIME_TYPE)
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    // The chooser passes the grant on only when the uri is in the clip as well.
    send.clipData = ClipData.newRawUri(INVITATION_FILE_NAME, uri)
    return try {
        context.startActivity(Intent.createChooser(send, "Send the invitation"))
        true
    } catch (missing: ActivityNotFoundException) {
        logFailure("open the share sheet for an invitation", missing)
        false
    }
}

private fun readingFrom(resolver: ContentResolver, uri: Uri) = PickedInvitation {
    val stream = resolver.openInputStream(uri) ?: throw IOException("the provider gave no stream for the picked file")
    stream.use { readCapped(it) }
}
