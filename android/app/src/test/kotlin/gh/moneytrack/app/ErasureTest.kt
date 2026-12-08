package gh.moneytrack.app

import gh.moneytrack.app.settings.BackupViewModel
import gh.moneytrack.app.settings.SettingStore
import gh.moneytrack.app.sharing.SharingRecords
import gh.moneytrack.core.Ledger
import gh.moneytrack.core.LedgerKey
import java.io.File
import java.io.IOException
import java.nio.file.Files
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import uniffi.mt_ffi.AccountKind

class ErasureTest {
    private val directory: File = Files.createTempDirectory("moneytrack-erase").toFile()
    private val ledgerFile = directory.resolve("ledger.db")
    private val scratch = directory.resolve("cache/backups")
    private val invitations = directory.resolve("cache/invitations")
    private var googleForgotten = 0
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val settings = MapStore(
        mutableMapOf(
            BackupViewModel.LAST_BACKUP_KEY to "1764684000000",
            "appearance" to "dark",
            SharingRecords.PICKED_FOLDER_KEY to "folder-1",
            SharingRecords.LAST_SYNC_AT_KEY to "1764684000000",
        ),
    )

    /** Stands in for the Keystore: a key until it is forgotten, then a new one. */
    private var key = ByteArray(LedgerKey.BYTE_COUNT) { 1 }
    private var forgottenWhileFileExisted: Boolean? = null
    private var openFails = false
    private val opened = mutableListOf<Ledger>()

    private lateinit var erasure: Erasure
    /** Held open part way through by a test that wants an open in flight. */
    private var openPause: CompletableDeferred<Unit>? = null
    private var openStarted = CompletableDeferred<Unit>()

    private val opening: Reopening<Ledger> = Reopening(scope) {
        erasure.whileQuiet {
            openStarted.complete(Unit)
            openPause?.await()
            check(!openFails) { "the Keystore is locked" }
            Ledger.open(ledgerFile, key).also { opened += it }
        }
    }

    init {
        erasure = Erasure(opening, ledgerFile, listOf(scratch, invitations), settings, forgetGoogle = { googleForgotten += 1 }) {
            forgottenWhileFileExisted = ledgerFile.exists()
            key = ByteArray(LedgerKey.BYTE_COUNT) { 2 }
        }
    }

    @AfterTest
    fun cleanUp() {
        opened.forEach(Ledger::close)
        scope.cancel()
        directory.deleteRecursively()
    }

    private class MapStore(val values: MutableMap<String, String>) : SettingStore {
        override fun read(key: String): String? = values[key]

        override fun write(key: String, value: String) {
            values[key] = value
        }

        override fun remove(key: String) {
            values.remove(key)
        }
    }

    @Test
    fun `erasing closes the ledger, deletes it, forgets its key, and the next open starts empty`() = runBlocking {
        val ledger = opening.current().await()
        ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        scratch.mkdirs()
        scratch.resolve("backup-1.mtbackup").writeText("on its way")
        invitations.mkdirs()
        invitations.resolve("moneytrack-invitation.mtinvite").writeText("sealed")

        erasure.run()

        assertFailsWith<IllegalStateException> { ledger.accounts() }
        assertEquals(false, forgottenWhileFileExisted, "the file goes before the key")
        assertFalse(scratch.exists())
        assertFalse(invitations.exists(), "a sealed invitation goes too")
        assertEquals(1, googleForgotten, "the app is signed out of Google here")
        assertNull(settings.values[BackupViewModel.LAST_BACKUP_KEY])
        assertTrue(SharingRecords.KEYS.none(settings.values::containsKey), "the shared ledger went with the file")
        assertEquals("dark", settings.values["appearance"], "the appearance belongs to the phone")
        // Opens under the new key, which only works because the old file is gone.
        assertTrue(opening.current().await().accounts().isEmpty())
    }

    @Test
    fun `a ledger that would not open is still erased`() = runBlocking {
        Ledger.open(ledgerFile, key).use { it.openAccount("Wallet", AccountKind.MOMO, "GHS", 0) }
        openFails = true
        assertFailsWith<IllegalStateException> { opening.current().await() }

        erasure.run()

        assertFalse(ledgerFile.exists())
        assertEquals(false, forgottenWhileFileExisted)
        openFails = false
        assertTrue(opening.current().await().accounts().isEmpty())
    }

    @Test
    fun `a ledger never opened is erased all the same`() = runBlocking {
        Ledger.open(ledgerFile, key).use { it.openAccount("Wallet", AccountKind.MOMO, "GHS", 0) }

        erasure.run()

        assertFalse(ledgerFile.exists())
        assertEquals(false, forgottenWhileFileExisted)
    }

    @Test
    fun `an open asked for during an erase waits for it to finish`() = runBlocking {
        Ledger.open(ledgerFile, key).use { it.openAccount("Wallet", AccountKind.MOMO, "GHS", 0) }
        var duringErase: Deferred<Ledger>? = null
        val waiting = Erasure(opening, ledgerFile, listOf(scratch, invitations), settings, forgetGoogle = { googleForgotten += 1 }) {
            duringErase = opening.current()
            // The window an open must not use: the file is gone and the old key not yet.
            Thread.sleep(OPEN_WINDOW_MILLIS)
            key = ByteArray(LedgerKey.BYTE_COUNT) { 2 }
        }
        erasure = waiting

        waiting.run()

        val fresh = duringErase!!.await()
        assertTrue(fresh.accounts().isEmpty())
        fresh.close()
        // Made under the key that is kept, so it still opens after a restart.
        Ledger.open(ledgerFile, key).use { assertTrue(it.accounts().isEmpty()) }
    }

    @Test
    fun `an erase that fails part way can be run again`() = runBlocking {
        Ledger.open(ledgerFile, key).close()
        directory.resolve("ledger.db-wal").apply { mkdirs() }.resolve("inside").writeText("x")

        assertFailsWith<IOException> { erasure.run() }
        assertNull(forgottenWhileFileExisted, "the key is kept while the file is")

        directory.resolve("ledger.db-wal").deleteRecursively()
        erasure.run()
        assertFalse(ledgerFile.exists())
    }

    @Test
    fun `a failed erase is said plainly and a finished one says nothing`() = runBlocking {
        assertEquals(ERASE_FAILED, eraseOrSay { throw IOException("could not delete ledger.db") })
        assertNull(eraseOrSay { })
    }

    @Test
    fun `an erase asked for while the ledger is opening waits for it, then shuts it`() = runBlocking {
        Ledger.open(ledgerFile, key).use { it.openAccount("Wallet", AccountKind.MOMO, "GHS", 0) }
        openPause = CompletableDeferred()
        val opened = opening.current()
        openStarted.await()

        val erasing = async(Dispatchers.Default) { erasure.run() }
        delay(PAUSE_MILLIS)
        assertFalse(erasing.isCompleted, "the erase waits for the open")
        openPause!!.complete(Unit)
        erasing.await()

        val ledger = opened.await()
        assertFailsWith<Exception> { ledger.accounts() }
        assertFalse(ledgerFile.exists())
        assertEquals(false, forgottenWhileFileExisted)
    }

    @Test
    fun `a key that will not go after the files have leaves a fresh ledger to open`() = runBlocking {
        Ledger.open(ledgerFile, key).use { it.openAccount("Wallet", AccountKind.MOMO, "GHS", 0) }
        val stuck = Erasure(opening, ledgerFile, listOf(scratch, invitations), settings, forgetGoogle = { googleForgotten += 1 }) { throw IllegalStateException("the Keystore said no") }
        erasure = stuck

        stuck.eraseAndSay()

        assertEquals(ERASE_FAILED, stuck.problem.value)
        assertEquals(1, stuck.finished.value)
        assertFalse(ledgerFile.exists())
        assertTrue(opening.current().await().accounts().isEmpty())
        stuck.dismissProblem()
        assertNull(stuck.problem.value)
    }

    @Test
    fun `an erase that works says nothing and is counted`() = runBlocking {
        erasure.eraseAndSay()

        assertNull(erasure.problem.value)
        assertEquals(1, erasure.finished.value)
    }

    @Test
    fun `screens opened before the latest erase hold a closed ledger`() {
        val watch = EraseWatch(seenAt = 2)

        assertFalse(holdsErasedLedger(watch, 2))
        assertTrue(holdsErasedLedger(watch, 3))
    }

    private companion object {
        /** Ample for an open that does not wait to make its file under the old key. */
        const val OPEN_WINDOW_MILLIS = 300L

        /** Long enough that an erase that did not wait would have finished. */
        const val PAUSE_MILLIS = 300L
    }
}
