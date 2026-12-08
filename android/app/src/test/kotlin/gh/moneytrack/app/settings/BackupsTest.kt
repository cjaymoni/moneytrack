package gh.moneytrack.app.settings

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.ui.NO_FILE_PICKER
import gh.moneytrack.app.ui.SaveTarget
import gh.moneytrack.core.Ledger
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.BackupSummaryDto
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.StoreException

class BackupsTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val phone = TestLedger()
    private val otherPhone = TestLedger()
    private val viewModels = TestViewModels()
    private val directory: File = Files.createTempDirectory("moneytrack-backups").toFile()
    private val utc: ZoneId = ZoneOffset.UTC
    private val now = Instant.parse("2026-12-02T14:00:00Z")

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        phone.delete()
        otherPhone.delete()
        directory.deleteRecursively()
    }

    /** A preferences file in memory. */
    private class MapStore(val values: MutableMap<String, String> = mutableMapOf()) : SettingStore {
        override fun read(key: String): String? = values[key]

        override fun write(key: String, value: String) {
            values[key] = value
        }

        override fun remove(key: String) {
            values.remove(key)
        }
    }

    private suspend fun <T> StateFlow<T>.reaches(test: (T) -> Boolean): T = withTimeout(5_000) { first(test) }

    private fun backups(ledger: Ledger, scratch: File = directory.resolve("scratch-${ledger.deviceId}"), history: SettingStore = MapStore()) =
        viewModels.keep { BackupViewModel(ledger, scratch, history, utc, now = { now }) }

    /** Waits for the step under way to finish, then returns where the flow is. */
    private suspend fun BackupViewModel.settled(): BackupStep {
        isBusy.reaches { !it }
        return step.value
    }

    /** A save target that copies, and remembers being told to discard. */
    private class CopyTarget(val destination: File) : SaveTarget {
        var discarded = false

        override suspend fun write(from: File) {
            from.copyTo(destination)
        }

        override suspend fun discard() {
            discarded = true
        }

        /** Asked to remove the file only if empty, as when nothing was written to it. */
        var discardedIfEmpty = false

        override suspend fun discardIfEmpty() {
            discardedIfEmpty = true
        }
    }

    private fun copyTo(destination: File) = CopyTarget(destination)

    private fun pickedFrom(source: File) = PickedBackup { to -> source.copyTo(to) }

    private suspend fun Ledger.withOneSpend() {
        val account = openAccount("Wallet", AccountKind.MOMO, "GHS", 0)
        record(account.id, Direction.OUT, 250, "GHS", "Kenkey", bookedAt = Instant.parse("2026-12-01T12:00:00Z"))
    }

    private val passphrase = "correct horse battery"

    // ----------------------------------------------------------------------- pure rules ----

    @Test
    fun `a passphrase is long enough, typed the same twice, counted as the store counts it`() {
        assertEquals("Use at least 10 characters.", passphraseProblem("123456789", "123456789", 10))
        assertNull(passphraseProblem("1234567890", "1234567890", 10))
        assertEquals("The two passphrases don't match.", passphraseProblem("1234567890", "1234567899", 10))
        // Nine letters, one written as e plus a combining accent: still nine to the store.
        val decomposed = "café 1234"
        assertEquals(10, decomposed.length)
        assertEquals("Use at least 10 characters.", passphraseProblem(decomposed, decomposed, 10))
        assertEquals("Use at least 10 characters.", passphraseProblem("", "", 10))
    }

    @Test
    fun `the store and the form agree on the shortest passphrase`() {
        assertEquals(10, Ledger.minPassphraseChars())
    }

    @Test
    fun `a backup is described by when it was made and what it holds`() {
        assertEquals("moneytrack-backup-2026-12-02.mtbackup", backupFileName(LocalDate.of(2026, 12, 2)))
        val summary = BackupSummaryDto("2026-12-02T14:00:00Z", 2, 1u, 412u)
        assertEquals("From Wednesday 2 December 2026: 1 account and 412 transactions.", backupSummaryText(summary, utc))
        assertEquals(
            "It holds 3 accounts and 1 transaction.",
            backupSummaryText(BackupSummaryDto("yesterday", 2, 3u, 1u), utc),
        )
    }

    @Test
    fun `the last backup is shown, and after a month a new one is asked for`() {
        assertEquals("Not backed up yet.", lastBackupText(null, now, utc))
        assertEquals("Last backed up Monday 16 November 2026.", lastBackupText(Instant.parse("2026-11-16T09:00:00Z"), now, utc))
        assertEquals(
            "Last backed up Sunday 1 November 2026. It's time for a new one.",
            lastBackupText(Instant.parse("2026-11-01T09:00:00Z"), now, utc),
        )
    }

    @Test
    fun `a backup from a newer build says to update, and other failures say what was asked`() {
        assertEquals(BackupViewModel.NEWER_BACKUP, backupRefusal(StoreException.SchemaTooNew(3, 2), "Not made.", "test"))
        assertEquals("Not made.", backupRefusal(IOException("disk full"), "Not made.", "test"))
        assertEquals("This file is not a Moneytrack backup.", backupRefusal(StoreException.Invalid("backup", "this file is not a Moneytrack backup"), "Not made.", "test"))
    }

    // ---------------------------------------------------------------------- the round trip ----

    @Test
    fun `a backup saved on one phone restores onto another`() = runBlocking {
        val ledger = phone.open().apply { withOneSpend() }
        val history = MapStore()
        val saving = backups(ledger, history = history)
        val saved = directory.resolve("chosen.mtbackup")

        saving.startBackup()
        saving.backUp(passphrase, "correct horse batterY")
        assertEquals(BackupStep.ChoosingPassphrase("The two passphrases don't match."), saving.step.value)
        saving.backUp(passphrase, passphrase)
        assertEquals(BackupStep.ReadyToSave("moneytrack-backup-2026-12-02.mtbackup"), saving.settled())
        saving.save(copyTo(saved))
        assertEquals(BackupStep.Idle, saving.settled())

        assertEquals("Backup saved. Keep the passphrase somewhere safe.", saving.done.value)
        assertEquals(now, saving.lastBackup.value)
        assertEquals(now.toEpochMilli().toString(), history.values[BackupViewModel.LAST_BACKUP_KEY])
        assertTrue(saved.length() > 0)

        val other = otherPhone.open()
        val restoring = backups(other)
        restoring.picked(pickedFrom(saved))
        assertEquals(BackupStep.Unlocking(), restoring.settled())
        restoring.unlock("wrong horse battery")
        assertEquals(BackupStep.Unlocking(BackupViewModel.WRONG_PASSPHRASE), restoring.settled())
        restoring.unlock(passphrase)
        val confirming = restoring.settled() as BackupStep.Confirming
        assertEquals(1u to 1u, confirming.summary.accounts to confirming.summary.transactions)
        assertTrue(other.accounts().isEmpty(), "nothing changes before it is confirmed")
        restoring.restore()
        assertEquals(BackupStep.Idle, restoring.settled())

        // Written by the ledger's own clock, so the day is the backup's, not a fixed one.
        assertEquals("Restored. " + backupSummaryText(confirming.summary, utc), restoring.done.value)
        assertTrue(restoring.done.value!!.endsWith(": 1 account and 1 transaction."))
        assertEquals(ledger.accounts().map { it.id to it.name }, other.accounts().map { it.id to it.name })
        // Never sent from the first phone, so it goes out as this phone's write.
        assertTrue(other.accounts().all { it.sync.deviceId == other.deviceId })
        assertNotEquals(ledger.deviceId, other.deviceId)
        assertTrue(directory.resolve("scratch-${ledger.deviceId}").listFiles().orEmpty().isEmpty())
        assertTrue(directory.resolve("scratch-${other.deviceId}").listFiles().orEmpty().isEmpty())
    }

    /** Restores as a phone in a shared ledger would: refusing until sharing is agreed. */
    private class InASharedLedger(private val ledger: Ledger, private val rows: UInt) : BackupRestorer {
        var restored = false

        override suspend fun restore(file: File, passphrase: String, isSharingAgreed: Boolean) {
            if (!isSharingAgreed) throw StoreException.WouldShare(rows)
            BackupRestorer.onto(ledger).restore(file, passphrase, isSharingAgreed = true)
            restored = true
        }
    }

    private suspend fun savedBackup(): File {
        val saved = directory.resolve("shared.mtbackup")
        phone.open().apply { withOneSpend() }.backUp(saved, passphrase)
        return saved
    }

    @Test
    fun `a phone in a shared ledger asks before sharing a backup's entries, and restores if told to`() = runBlocking {
        val saved = savedBackup()
        val other = otherPhone.open()
        val restorer = InASharedLedger(other, 2u)
        val restoring = viewModels.keep {
            BackupViewModel(other, directory.resolve("scratch-share"), MapStore(), utc, now = { now }, restorer = restorer)
        }
        restoring.picked(pickedFrom(saved))
        restoring.settled()
        restoring.unlock(passphrase)
        val confirming = restoring.settled() as BackupStep.Confirming

        restoring.restore()

        assertEquals(BackupStep.ConfirmingShare(confirming.summary, 2u), restoring.settled())
        assertNull(restoring.problem.value)
        assertTrue(other.accounts().isEmpty(), "nothing changes before sharing is agreed")
        restoring.restoreSharing()
        assertEquals(BackupStep.Idle, restoring.settled())
        assertTrue(restorer.restored)
        assertEquals("Restored. " + backupSummaryText(confirming.summary, utc), restoring.done.value)
        assertEquals(1, other.accounts().size)
        assertTrue(directory.resolve("scratch-share").listFiles().orEmpty().isEmpty())
    }

    @Test
    fun `declining to share a backup's entries leaves the phone as it was`() = runBlocking {
        val saved = savedBackup()
        val other = otherPhone.open()
        val restorer = InASharedLedger(other, 1u)
        val restoring = viewModels.keep {
            BackupViewModel(other, directory.resolve("scratch-share"), MapStore(), utc, now = { now }, restorer = restorer)
        }
        restoring.picked(pickedFrom(saved))
        restoring.settled()
        restoring.unlock(passphrase)
        restoring.settled()
        restoring.restore()
        assertTrue(restoring.settled() is BackupStep.ConfirmingShare)

        restoring.cancel()

        assertEquals(BackupStep.Idle, restoring.step.value)
        assertTrue(other.accounts().isEmpty())
        assertTrue(directory.resolve("scratch-share").listFiles().orEmpty().isEmpty())
    }

    @Test
    fun `an agreed restore that fails says nothing changed and keeps nothing`() = runBlocking {
        val saved = savedBackup()
        val other = otherPhone.open()
        val failing = BackupRestorer { _, _, isSharingAgreed ->
            if (!isSharingAgreed) throw StoreException.WouldShare(2u)
            throw StoreException.Database("commit a restore", "disk I/O error")
        }
        val restoring = viewModels.keep {
            BackupViewModel(other, directory.resolve("scratch-share"), MapStore(), utc, now = { now }, restorer = failing)
        }
        restoring.picked(pickedFrom(saved))
        restoring.settled()
        restoring.unlock(passphrase)
        restoring.settled()
        restoring.restore()
        assertTrue(restoring.settled() is BackupStep.ConfirmingShare)

        restoring.restoreSharing()

        assertEquals(BackupStep.Idle, restoring.settled())
        assertEquals(BackupViewModel.RESTORE_FAILED, restoring.problem.value)
        assertNull(restoring.done.value)
        assertTrue(other.accounts().isEmpty())
        assertTrue(directory.resolve("scratch-share").listFiles().orEmpty().isEmpty())
    }

    @Test
    fun `a restore the screens were not told of is still a restore`() = runBlocking {
        val saved = savedBackup()
        val other = otherPhone.open()
        val unshown = BackupRestorer { file, passphrase, isSharingAgreed ->
            BackupRestorer.onto(other).restore(file, passphrase, isSharingAgreed)
            throw StoreException.RestoredNotShown("the database lock is poisoned")
        }
        val restoring = viewModels.keep {
            BackupViewModel(other, directory.resolve("scratch-unshown"), MapStore(), utc, now = { now }, restorer = unshown)
        }
        restoring.picked(pickedFrom(saved))
        restoring.settled()
        restoring.unlock(passphrase)
        val confirming = restoring.settled() as BackupStep.Confirming

        restoring.restore()

        assertEquals(BackupStep.Idle, restoring.settled())
        assertNull(restoring.problem.value)
        assertEquals(
            "Restored. " + backupSummaryText(confirming.summary, utc) + " " + BackupViewModel.RESTORED_NOT_SHOWN,
            restoring.done.value,
        )
        assertEquals(1, other.accounts().size)
        assertTrue(directory.resolve("scratch-unshown").listFiles().orEmpty().isEmpty())
    }

    @Test
    fun `the share warning counts items`() {
        assertTrue(shareWarning(1u).startsWith("Restoring this backup will send 1 item to"))
        assertTrue(shareWarning(3u).startsWith("Restoring this backup will send 3 items to"))
    }

    // ---------------------------------------------------------------- stopping part way ----

    @Test
    fun `closing the save dialog keeps nothing and records no backup`() = runBlocking {
        val ledger = phone.open().apply { withOneSpend() }
        val scratch = directory.resolve("scratch")
        val saving = backups(ledger, scratch)

        saving.startBackup()
        saving.backUp(passphrase, passphrase)
        saving.settled()
        assertEquals(1, scratch.listFiles().orEmpty().size)
        saving.cancel()

        assertEquals(BackupStep.Idle, saving.step.value)
        assertTrue(scratch.listFiles().orEmpty().isEmpty())
        assertNull(saving.lastBackup.value)
    }

    @Test
    fun `a save that fails says so and records no backup`() = runBlocking {
        val saving = backups(phone.open())

        saving.startBackup()
        saving.backUp(passphrase, passphrase)
        saving.settled()
        saving.save(
            object : SaveTarget {
                override suspend fun write(from: File) = throw IOException("the provider went away")

                override suspend fun discard() = Unit

                override suspend fun discardIfEmpty() = Unit
            },
        )

        assertEquals(BackupStep.Idle, saving.settled())
        assertEquals("The backup was not saved. Try again.", saving.problem.value)
        assertNull(saving.lastBackup.value)
        assertNull(saving.done.value)
    }

    @Test
    fun `a save dialog answered after the process was replaced asks to back up again`() = runBlocking {
        val saving = backups(phone.open())

        val target = copyTo(directory.resolve("chosen.mtbackup"))
        saving.save(target)

        assertEquals("That backup is no longer ready. Back up again.", saving.problem.value)
        withTimeout(5_000) { while (!target.discardedIfEmpty) kotlinx.coroutines.delay(10) }
        assertTrue(!target.discarded, "nothing was written, so a file the person chose to overwrite must not be removed outright")
        assertEquals(BackupStep.Idle, saving.step.value)
        assertTrue(!directory.resolve("chosen.mtbackup").exists())
    }

    @Test
    fun `cancelling a restore at the confirmation leaves the ledger alone`() = runBlocking {
        val ledger = phone.open().apply { withOneSpend() }
        val saved = directory.resolve("chosen.mtbackup")
        ledger.backUp(saved, passphrase)
        val other = otherPhone.open()
        val scratch = directory.resolve("scratch")
        val restoring = backups(other, scratch)

        restoring.picked(pickedFrom(saved))
        restoring.settled()
        restoring.unlock(passphrase)
        restoring.settled()
        restoring.cancel()
        restoring.restore()

        assertEquals("Pick the backup again.", restoring.problem.value)
        assertTrue(other.accounts().isEmpty())
        assertTrue(scratch.listFiles().orEmpty().isEmpty())
    }

    // -------------------------------------------------------------------- refused files ----

    @Test
    fun `a file that is not a backup opens with no passphrase`() = runBlocking {
        val notes = directory.resolve("notes.txt").apply { writeText("shopping: kenkey, shito, fish, and a lot more besides") }
        val restoring = backups(otherPhone.open())

        restoring.picked(pickedFrom(notes))
        restoring.settled()
        restoring.unlock("")
        assertEquals(BackupStep.Unlocking("Enter the backup's passphrase."), restoring.step.value)
        restoring.unlock(passphrase)

        assertEquals(BackupStep.Unlocking(BackupViewModel.WRONG_PASSPHRASE), restoring.settled())
    }

    @Test
    fun `a picked file that cannot be copied ends the restore`() = runBlocking {
        val scratch = directory.resolve("scratch")
        val restoring = backups(otherPhone.open(), scratch)

        restoring.picked { to ->
            to.writeText("half")
            throw IOException("the provider went away")
        }

        assertEquals(BackupStep.Idle, restoring.settled())
        assertEquals("That file could not be read. Try again.", restoring.problem.value)
        assertTrue(scratch.listFiles().orEmpty().isEmpty())
    }

    // ------------------------------------------------------------------ remembered state ----

    @Test
    fun `scratch files left by a process that died are cleared`() = runBlocking {
        val scratch = directory.resolve("scratch").apply { mkdirs() }
        scratch.resolve("backup-left.mtbackup").writeText("left over")
        val saving = backups(phone.open(), scratch)

        saving.startBackup()
        saving.backUp(passphrase, passphrase)
        saving.settled()

        assertEquals(listOf("backup"), scratch.listFiles().orEmpty().map { it.name.substringBefore('-') })
    }

    @Test
    fun `the last backup time survives a restart and a garbled one reads as never`() = runBlocking {
        val ledger = phone.open()
        val at = Instant.parse("2026-11-20T08:30:00Z")

        assertEquals(at, backups(ledger, history = MapStore(mutableMapOf(BackupViewModel.LAST_BACKUP_KEY to at.toEpochMilli().toString()))).lastBackup.value)
        assertNull(backups(ledger, history = MapStore(mutableMapOf(BackupViewModel.LAST_BACKUP_KEY to "soon"))).lastBackup.value)
    }

    @Test
    fun `a restore that fails says nothing on the phone changed`() = runBlocking {
        val ledger = phone.open().apply { withOneSpend() }
        val saved = directory.resolve("chosen.mtbackup")
        ledger.backUp(saved, passphrase)
        val other = otherPhone.open()
        val restoring = backups(other)
        restoring.picked(pickedFrom(saved))
        restoring.settled()
        restoring.unlock(passphrase)
        restoring.settled()
        other.shut()

        restoring.restore()

        assertEquals(BackupStep.Idle, restoring.settled())
        assertEquals("That backup could not be restored. Nothing on this phone was changed.", restoring.problem.value)
    }

    @Test
    fun `a picked file too large to be a backup is refused before it fills the phone`() = runBlocking {
        val copied = java.io.ByteArrayOutputStream()
        assertFailsWithTooLarge { copyCapped(java.io.ByteArrayInputStream(ByteArray(11)), copied, most = 10) }
        assertTrue(copied.size() <= 10)
        val fits = java.io.ByteArrayOutputStream()
        copyCapped(java.io.ByteArrayInputStream(ByteArray(10)), fits, most = 10)
        assertEquals(10, fits.size())

        val restoring = backups(otherPhone.open())
        restoring.picked { throw TooLargeForABackup() }

        assertEquals(BackupStep.Idle, restoring.settled())
        assertEquals(BackupViewModel.TOO_LARGE, restoring.problem.value)
    }

    private fun assertFailsWithTooLarge(block: () -> Unit) {
        kotlin.test.assertFailsWith<TooLargeForABackup> { block() }
    }

    @Test
    fun `a phone with no file dialog ends the backup, says so, and keeps nothing`() = runBlocking {
        val scratch = directory.resolve("no-picker")
        val viewModel = backups(phone.open(), scratch = scratch)
        viewModel.startBackup()
        viewModel.backUp(passphrase, passphrase)
        viewModel.settled()

        viewModel.noFilePicker()

        assertEquals(BackupStep.Idle, viewModel.step.value)
        assertEquals(NO_FILE_PICKER, viewModel.problem.value)
        assertTrue(scratch.listFiles().orEmpty().isEmpty())
    }

    @Test
    fun `a save dialog answered while the backup is still being written removes the file only if empty`() = runBlocking {
        val viewModel = backups(phone.open().also { it.withOneSpend() })
        viewModel.startBackup()
        viewModel.backUp(passphrase, passphrase)
        assertTrue(viewModel.isBusy.value)
        val target = copyTo(directory.resolve("early.mtbackup"))

        viewModel.save(target)

        withTimeout(5_000) { while (!target.discardedIfEmpty) kotlinx.coroutines.delay(10) }
        assertTrue(!target.discarded)
        assertTrue(viewModel.settled() is BackupStep.ReadyToSave)
    }

    @Test
    fun `a phone with no open dialog says so when restoring`() = runBlocking {
        val viewModel = backups(phone.open())

        viewModel.noFilePicker()

        assertEquals(BackupStep.Idle, viewModel.step.value)
        assertEquals(NO_FILE_PICKER, viewModel.problem.value)
    }
}
