package gh.moneytrack.app.settings

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.NO_FILE_PICKER
import gh.moneytrack.app.ui.SaveTarget
import gh.moneytrack.app.ui.ScratchFolder
import gh.moneytrack.app.ui.logFailure
import gh.moneytrack.app.ui.longDate
import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.core.Ledger
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.text.Normalizer
import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeParseException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.mt_ffi.BackupSummaryDto
import uniffi.mt_ffi.StoreException

/** The suffix every backup is saved under, so the save dialog suggests one. */
const val BACKUP_EXTENSION = "mtbackup"

/** The folder under the app's cache where a backup sits between Rust and a system dialog. */
const val BACKUP_SCRATCH = "backups"

/** What the save and open dialogs are told a backup is: an opaque file. */
const val BACKUP_MIME_TYPE = "application/octet-stream"

/** Said with every passphrase prompt, because it is the one thing that cannot be undone. */
const val PASSPHRASE_WARNING =
    "You'll need this passphrase to restore. It isn't stored anywhere, and no one can recover it if you forget it."

/** A backup older than this, or none at all, gets a nudge in Settings. */
val BACKUP_DUE_AFTER: Duration = Duration.ofDays(30)

/** The most a picked file may hold: far beyond any ledger, short of filling the phone. */
const val MOST_BACKUP_BYTES: Long = 512L * 1024 * 1024

/** A picked file larger than [MOST_BACKUP_BYTES]. */
class TooLargeForABackup : IOException("the file is larger than any backup")

/**
 * Copies [input] to [output], refusing with [TooLargeForABackup] once more than [most] bytes
 * have come, so a huge pick cannot fill the phone before it is refused.
 */
fun copyCapped(input: InputStream, output: OutputStream, most: Long = MOST_BACKUP_BYTES) {
    val buffer = ByteArray(COPY_BUFFER_BYTES)
    var copied = 0L
    while (true) {
        val read = input.read(buffer)
        if (read < 0) return
        copied += read
        if (copied > most) throw TooLargeForABackup()
        output.write(buffer, 0, read)
    }
}

private const val COPY_BUFFER_BYTES = 64 * 1024

/** The file chosen in the system open dialog, behind an interface for tests. */
fun interface PickedBackup {
    /** Copies the chosen file to [to]. */
    suspend fun copyTo(to: File)
}

/**
 * Restoring a backup onto the ledger: the one step a test cannot reach through a real
 * ledger, since only a phone in a shared ledger is ever asked whether to share.
 */
fun interface BackupRestorer {
    /**
     * Restores [file] under [passphrase]. Unless [isSharingAgreed], throws
     * [StoreException.WouldShare] rather than send a shared ledger's members rows they may never have had.
     */
    suspend fun restore(file: File, passphrase: String, isSharingAgreed: Boolean)

    companion object {
        /** Restores onto [ledger]. */
        fun onto(ledger: Ledger) = BackupRestorer { file, passphrase, isSharingAgreed ->
            if (isSharingAgreed) ledger.restoreSharingUnsent(file, passphrase) else ledger.restore(file, passphrase)
        }
    }
}

/** Where the backup flow is. Holds nothing secret: the passphrase is kept out of it. */
sealed interface BackupStep {
    data object Idle : BackupStep

    /** Asking for a new passphrase, twice; [problem] says what was wrong with the last try. */
    data class ChoosingPassphrase(val problem: String? = null) : BackupStep

    /** The backup is written to a scratch file; the save dialog should open with [fileName]. */
    data class ReadyToSave(val fileName: String) : BackupStep

    /** A picked file is copied; asking for its passphrase. */
    data class Unlocking(val problem: String? = null) : BackupStep

    /** The passphrase opened it; asking whether to replace everything with what it holds. */
    data class Confirming(val summary: BackupSummaryDto) : BackupStep

    /**
     * This phone is in a shared ledger, and restoring would send its members [rows] rows they
     * may never have had; asking whether to go ahead anyway. Nothing has changed yet.
     */
    data class ConfirmingShare(val summary: BackupSummaryDto, val rows: UInt) : BackupStep
}

/** Said when a restore would send a shared ledger's members rows they may never have had. */
fun shareWarning(rows: UInt): String {
    val counted = if (rows == 1u) "1 item" else "$rows items"
    return "Restoring this backup will send $counted to everyone you share this ledger with, " +
        "and they may not have seen them before."
}

/**
 * Why [passphrase] cannot be used for a new backup, or null if it can. Characters are
 * counted as the store counts them, after composing accents, so the two never disagree.
 */
fun passphraseProblem(passphrase: String, confirmation: String, fewest: Int): String? {
    val composed = Normalizer.normalize(passphrase, Normalizer.Form.NFC)
    return when {
        composed.codePointCount(0, composed.length) < fewest -> "Use at least $fewest characters."
        passphrase != confirmation -> "The two passphrases don't match."
        else -> null
    }
}

/** The name the save dialog suggests for a backup made on [day]. */
fun backupFileName(day: LocalDate): String = "moneytrack-backup-$day.$BACKUP_EXTENSION"

/** "From Wednesday 2 December 2026: 3 accounts and 412 transactions." */
fun backupSummaryText(summary: BackupSummaryDto, zone: ZoneId): String {
    val holds = "${counted(summary.accounts, "account")} and ${counted(summary.transactions, "transaction")}"
    return try {
        "From ${longDate(Instant.parse(summary.writtenAt), zone)}: $holds."
    } catch (unreadable: DateTimeParseException) {
        logFailure("read when a backup was written", unreadable)
        "It holds $holds."
    }
}

/** When the last backup was saved, and whether another is due, for the line under the button. */
fun lastBackupText(last: Instant?, now: Instant, zone: ZoneId): String = when {
    last == null -> "Not backed up yet."
    Duration.between(last, now) > BACKUP_DUE_AFTER -> "Last backed up ${longDate(last, zone)}. It's time for a new one."
    else -> "Last backed up ${longDate(last, zone)}."
}

/**
 * What to tell the person when a backup step fails: a backup from a newer build says so,
 * the store's own refusal is shown when there is one, and otherwise [sentence].
 */
fun backupRefusal(failure: Exception, sentence: String, operation: String): String = refusalOr(
    failure,
    when (failure) {
        is StoreException.SchemaTooNew -> BackupViewModel.NEWER_BACKUP
        is TooLargeForABackup -> BackupViewModel.TOO_LARGE
        else -> sentence
    },
    operation,
)

private fun counted(count: UInt, noun: String) = if (count == 1u) "1 $noun" else "$count ${noun}s"

/**
 * Backing up to a file the person saves where they like, and restoring from one they pick.
 *
 * Both directions go through a scratch file in [scratch], a directory this owns: Rust writes
 * and reads plain paths, and the system dialogs hand back content URIs. A scratch file
 * lives only as long as one flow, and any left by a process that died mid-flow are removed
 * when this starts. A backup file is encrypted, so a leftover was never readable, but it
 * still takes space nobody can see.
 *
 * The passphrase is held in memory only between being typed and being used, never in
 * [step] (whose `toString` might reach a log), and never written anywhere.
 */
class BackupViewModel(
    private val ledger: Ledger,
    scratch: File,
    private val history: SettingStore,
    private val zone: ZoneId,
    private val now: () -> Instant = Instant::now,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val restorer: BackupRestorer = BackupRestorer.onto(ledger),
) : ViewModel() {
    private val scratchFolder = ScratchFolder(scratch, "backup")

    private val mutableStep = MutableStateFlow<BackupStep>(BackupStep.Idle)
    val step: StateFlow<BackupStep> = mutableStep.asStateFlow()

    private val mutableLastBackup = MutableStateFlow(readLastBackup())

    /** When a backup was last saved from this phone, or null if never. */
    val lastBackup: StateFlow<Instant?> = mutableLastBackup.asStateFlow()

    private val mutableDone = MutableStateFlow<String?>(null)
    val done: StateFlow<String?> = mutableDone.asStateFlow()

    private val mutableProblem = MutableStateFlow<String?>(null)
    val problem: StateFlow<String?> = mutableProblem.asStateFlow()

    private val mutableIsBusy = MutableStateFlow(false)
    val isBusy: StateFlow<Boolean> = mutableIsBusy.asStateFlow()

    /** The fewest characters a passphrase may have, as the store will check it. */
    val fewestCharacters: Int = Ledger.minPassphraseChars()

    /** The scratch file of the flow under way: the written backup, or the picked copy. */
    private var pending: File? = null

    /** The passphrase that opened [pending], between inspecting it and restoring it. */
    private var unlockedWith: String? = null

    private val swept: Job = viewModelScope.launch(io) { scratchFolder.sweep() }

    /** Starts a backup by asking for its passphrase. */
    fun startBackup() {
        if (mutableIsBusy.value) return
        endFlow()
        clearMessages()
        mutableStep.value = BackupStep.ChoosingPassphrase()
    }

    /** Writes the backup under [passphrase] to a scratch file, then asks where to save it. */
    fun backUp(passphrase: String, confirmation: String) {
        val refused = passphraseProblem(passphrase, confirmation, fewestCharacters)
        if (refused != null) {
            mutableStep.value = BackupStep.ChoosingPassphrase(refused)
            return
        }
        work("write a backup", "The backup was not made. Try again.") {
            val file = scratchFile("backup")
            ledger.backUp(file, passphrase)
            pending = file
            mutableStep.value = BackupStep.ReadyToSave(backupFileName(now().atZone(zone).toLocalDate()))
        }
    }

    /** Copies the written backup to where the person chose, and remembers when. */
    fun save(target: SaveTarget) {
        if (mutableIsBusy.value) {
            // Nothing will be written into the file the dialog just made, so it goes.
            viewModelScope.launch(io) { target.discardIfEmpty() }
            return
        }
        val file = pending
        if (file == null) {
            // The process was replaced while the save dialog was open; the scratch file went
            // with it, and the file the dialog made would stay empty.
            endFlow()
            mutableProblem.value = "That backup is no longer ready. Back up again."
            viewModelScope.launch(io) { target.discardIfEmpty() }
            return
        }
        work("save a backup", "The backup was not saved. Try again.") {
            withContext(io) { target.write(file) }
            val savedAt = now()
            history.write(LAST_BACKUP_KEY, savedAt.toEpochMilli().toString())
            mutableLastBackup.value = savedAt
            endFlow()
            mutableDone.value = "Backup saved. Keep the passphrase somewhere safe."
        }
    }

    /** Copies the picked file to a scratch file, then asks for its passphrase. */
    fun picked(source: PickedBackup) {
        if (mutableIsBusy.value) return
        endFlow()
        work("copy a picked backup", "That file could not be read. Try again.") {
            val file = scratchFile("restore")
            pending = file
            withContext(io) { source.copyTo(file) }
            mutableStep.value = BackupStep.Unlocking()
        }
    }

    /** Opens the picked backup with [passphrase] and shows what it holds. */
    fun unlock(passphrase: String) {
        val file = pending
        if (file == null) {
            endFlow()
            mutableProblem.value = "Pick the backup again."
            return
        }
        if (passphrase.isEmpty()) {
            mutableStep.value = BackupStep.Unlocking("Enter the backup's passphrase.")
            return
        }
        work("read a backup", "That backup could not be read. Try again.") {
            try {
                val summary = Ledger.inspectBackup(file, passphrase)
                unlockedWith = passphrase
                mutableStep.value = BackupStep.Confirming(summary)
            } catch (locked: StoreException.Unreadable) {
                // A wrong passphrase and a file that is not a database look the same, by design.
                logFailure("read a backup", locked)
                mutableStep.value = BackupStep.Unlocking(WRONG_PASSPHRASE)
            }
        }
    }

    /** Replaces everything on this phone with the backup being confirmed. */
    fun restore() {
        val file = pending
        val passphrase = unlockedWith
        val confirming = mutableStep.value as? BackupStep.Confirming
        if (file == null || passphrase == null || confirming == null) {
            endFlow()
            mutableProblem.value = "Pick the backup again."
            return
        }
        work("restore a backup", RESTORE_FAILED) {
            try {
                restoreAndSay(file, passphrase, isSharingAgreed = false, confirming.summary)
            } catch (sharing: StoreException.WouldShare) {
                // Nothing changed: ask, keeping the copy and its passphrase for the answer.
                mutableStep.value = BackupStep.ConfirmingShare(confirming.summary, sharing.rows)
            }
        }
    }

    /** Restores the backup being confirmed even though its rows go to the shared ledger. */
    fun restoreSharing() {
        val file = pending
        val passphrase = unlockedWith
        val confirming = mutableStep.value as? BackupStep.ConfirmingShare
        if (file == null || passphrase == null || confirming == null) {
            endFlow()
            mutableProblem.value = "Pick the backup again."
            return
        }
        work("restore a backup, sharing its unsent rows", RESTORE_FAILED) {
            restoreAndSay(file, passphrase, isSharingAgreed = true, confirming.summary)
        }
    }

    /**
     * Restores, ends the flow and says so. A restore that went through but whose screens were
     * not told is still a restore: saying it failed would claim nothing changed.
     */
    private suspend fun restoreAndSay(file: File, passphrase: String, isSharingAgreed: Boolean, summary: BackupSummaryDto) {
        var said = "Restored. " + backupSummaryText(summary, zone)
        try {
            restorer.restore(file, passphrase, isSharingAgreed)
        } catch (unshown: StoreException.RestoredNotShown) {
            logFailure("tell the screens about a restore", unshown)
            said += " " + RESTORED_NOT_SHOWN
        }
        endFlow()
        mutableDone.value = said
    }

    /** A system file dialog could not be opened: the flow ends, saying why. */
    fun noFilePicker() {
        endFlow()
        clearMessages()
        mutableProblem.value = NO_FILE_PICKER
    }

    /** Stops the flow under way, at any step, and removes its scratch file. */
    fun cancel() {
        if (mutableIsBusy.value) return
        endFlow()
    }

    override fun onCleared() {
        pending?.let(::remove)
    }

    /**
     * Runs one step of a flow, holding every other until it ends. A refusal that means the
     * flow cannot go on ends it and says why; the scratch file goes with it.
     */
    private fun work(operation: String, sentence: String, step: suspend () -> Unit) {
        if (mutableIsBusy.value) return
        mutableIsBusy.value = true
        clearMessages()
        viewModelScope.launch {
            try {
                swept.join()
                step()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                endFlow()
                mutableProblem.value = backupRefusal(failure, sentence, operation)
            } finally {
                mutableIsBusy.value = false
            }
        }
    }

    private fun endFlow() {
        pending?.let(::remove)
        pending = null
        unlockedWith = null
        mutableStep.value = BackupStep.Idle
    }

    private fun clearMessages() {
        mutableDone.value = null
        mutableProblem.value = null
    }

    /** A fresh name in the scratch folder; the store refuses to write over a file, so it must not exist. */
    private fun scratchFile(purpose: String): File = scratchFolder.fresh(purpose, BACKUP_EXTENSION)

    private fun remove(file: File) = scratchFolder.remove(file)

    private fun readLastBackup(): Instant? {
        val stored = history.read(LAST_BACKUP_KEY) ?: return null
        return stored.toLongOrNull()?.let(Instant::ofEpochMilli) ?: null.also {
            logFailure("read when the last backup was saved", IllegalStateException("unreadable “$stored”"))
        }
    }

    companion object {
        const val LAST_BACKUP_KEY = "last_backup_at"
        const val WRONG_PASSPHRASE = "That passphrase doesn't open this file. Check it, or pick a different file."
        const val NEWER_BACKUP = "This backup was made by a newer version of Moneytrack. Update the app, then try again."
        const val TOO_LARGE = "That file is far too large to be a Moneytrack backup."
        const val RESTORE_FAILED = "That backup could not be restored. Nothing on this phone was changed."
        const val RESTORED_NOT_SHOWN = "If anything looks out of date, close Moneytrack and open it again."
    }
}
