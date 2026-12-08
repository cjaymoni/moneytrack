package gh.moneytrack.app.sharing

import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import uniffi.mt_ffi.ChangedTable
import uniffi.mt_ffi.ShareException

@OptIn(ExperimentalCoroutinesApi::class)
class SharedSyncTest {
    private val calls = FakeCalls(shared = sharedLedger())
    private val access = FakeAccess()
    private val store = MapStore()
    private val records = SharingRecords(store).also { it.markPicked("folder-1") }
    private var revision: ULong = 0u

    private fun TestScope.syncing() = SharedSync(
        calls, access, records, backgroundScope,
        revision = { revision },
        now = { Instant.ofEpochMilli(testScheduler.currentTime) },
    )

    @Test
    fun `a sync sends with a fresh token and keeps what it did`() = runTest {
        calls.syncReport = report(pushed = 2u, received = 1u)
        val sync = syncing()
        assertTrue(sync.sync(isInteractive = false))
        assertEquals(listOf("token-1"), calls.tokensUsed)
        assertEquals(listOf(false), access.asked)
        val last = sync.status.value.last
        assertEquals(listOf("Sent 2 changes.", "Received 1 change."), last?.said)
        assertEquals(last, records.lastSync(), "kept across launches")
        assertFalse(sync.status.value.isRunning)
    }

    // These pin "not kept, so not shown". They cannot catch a stale read of the status between
    // the record and the update: the hook runs before both, and nothing can run between them.
    @Test
    fun `a sync whose files were forgotten while it ran is neither kept nor shown`() = runTest {
        val earlier = LastSync(Instant.parse("2026-12-01T09:00:00Z"), listOf("Received 1 change."))
        records.recordSync("folder-1", earlier)
        calls.syncReport = report(pushed = 2u, received = 1u)
        calls.duringSync = { records.forgetPicked() }
        val sync = syncing()
        sync.sync(isInteractive = true)
        assertEquals(earlier, sync.status.value.last, "the last sync kept is still the one shown")
        assertEquals(earlier, records.lastSync())
    }

    @Test
    fun `a sync running across a leave does not bring the old last sync back`() = runTest {
        records.recordSync("folder-1", LastSync(Instant.parse("2026-12-01T09:00:00Z"), listOf("Received 1 change.")))
        calls.syncReport = report(pushed = 2u, received = 1u)
        val sync = syncing()
        assertNotNull(sync.status.value.last)
        // As SharingViewModel.leave does, while Drive is still busy with the sync.
        calls.duringSync = {
            records.forget()
            sync.forget()
            assertTrue(sync.status.value.isRunning, "leaving mid-sync still shows the sync running")
        }
        sync.sync(isInteractive = true)
        assertNull(sync.status.value.last)
        assertNull(records.lastSync())
    }

    @Test
    fun `the last sync is there from the start`() = runTest {
        val kept = LastSync(Instant.parse("2026-12-01T09:00:00Z"), listOf("Received 1 change."))
        records.recordSync("folder-1", kept)
        assertEquals(kept, syncing().status.value.last)
    }

    @Test
    fun `nothing happens on a phone in no shared ledger`() = runTest {
        calls.shared = null
        syncing().sync(isInteractive = true)
        assertTrue(access.asked.isEmpty(), "Google is not even asked")
        assertEquals(0, calls.syncs)
    }

    @Test
    fun `nothing happens until the shared files are picked`() = runTest {
        records.forget()
        val sync = syncing()
        sync.sync(isInteractive = true)
        assertEquals(0, calls.syncs)
        assertNull(sync.status.value.problem)
    }

    @Test
    fun `an automatic sync that needs Google's sign-in asks the person instead`() = runTest {
        access.silently = TokenResult.NeedsSignIn
        val sync = syncing()
        sync.sync(isInteractive = false)
        assertEquals(0, calls.syncs)
        assertTrue(sync.status.value.needsSignIn)
        assertNull(sync.status.value.problem)
    }

    @Test
    fun `an expired sign-in from Drive asks the person too, and a later sync clears it`() = runTest {
        calls.failSync = ShareException.SignIn()
        val sync = syncing()
        sync.sync(isInteractive = false)
        assertTrue(sync.status.value.needsSignIn)
        sync.syncNow().join()
        assertFalse(sync.status.value.needsSignIn)
        assertEquals(listOf(false, true), access.asked, "only the asked-for sync may show Google's sign-in")
        assertEquals(listOf(null, "token-1"), access.refused, "the refused token is cleared before asking again")
        assertEquals(listOf("token-2"), calls.tokensUsed, "the next sync sends a different token")
    }

    @Test
    fun `a refused sync says why in plain words and keeps the last good one`() = runTest {
        val sync = syncing()
        sync.sync(isInteractive = false)
        val good = sync.status.value.last
        calls.failSync = ShareException.Offline("read slot", "timed out")
        sync.sync(isInteractive = false)
        assertEquals(shareErrorText(ShareException.Offline("a", "b")), sync.status.value.problem)
        assertEquals(good, sync.status.value.last)
    }

    @Test
    fun `a sign-in the person closed or Google could not show says so`() = runTest {
        val sync = syncing()
        access.answer = TokenResult.Declined
        sync.syncNow().join()
        assertEquals(SIGN_IN_DECLINED, sync.status.value.problem)
        access.answer = TokenResult.Failed(IllegalStateException("no Play services"))
        sync.syncNow().join()
        assertEquals(SIGN_IN_FAILED, sync.status.value.problem)
        assertEquals(0, calls.syncs)
    }

    @Test
    fun `a failure reading the shared ledger is said, not thrown`() = runTest {
        calls.failNext = ShareException.Ledger("read", "locked")
        val sync = syncing()
        sync.sync(isInteractive = false)
        assertEquals(shareErrorText(ShareException.Ledger("a", "b")), sync.status.value.problem)
    }

    @Test
    fun `never two at once`() = runTest {
        val gate = CompletableDeferred<Unit>()
        calls.syncGate = gate
        val sync = syncing()
        val first = async { sync.sync(isInteractive = false) }
        runCurrent()
        assertTrue(sync.status.value.isRunning)
        assertFalse(sync.sync(isInteractive = true), "a second is not tried while the first runs")
        gate.complete(Unit)
        assertTrue(first.await())
        assertEquals(1, calls.syncs)
        assertFalse(sync.status.value.isRunning)
    }

    @Test
    fun `a change syncs once the ledger has been quiet for thirty seconds`() = runTest {
        val sync = syncing()
        sync.changed(1u)
        advanceTimeBy(20_000)
        sync.changed(2u)
        advanceTimeBy(29_000)
        runCurrent()
        assertEquals(0, calls.syncs, "each change restarts the wait")
        advanceTimeBy(1_001)
        runCurrent()
        assertEquals(1, calls.syncs)
        pastTheWait()
        assertEquals(1, calls.syncs, "one sync for the burst")
    }

    /** Past the quiet wait, running what it set off; background work is not run by `advanceUntilIdle`. */
    private fun TestScope.pastTheWait() {
        advanceTimeBy(SYNC_AFTER_QUIET.toMillis() + 1)
        runCurrent()
    }

    @Test
    fun `changes a sync wrote or sent do not start another`() = runTest {
        val sync = syncing()
        sync.changed(1u)
        revision = 5u
        pastTheWait()
        assertEquals(1, calls.syncs)
        sync.changed(4u)
        sync.changed(5u)
        pastTheWait()
        assertEquals(1, calls.syncs)
        sync.changed(6u)
        pastTheWait()
        assertEquals(2, calls.syncs, "a change made after the sync goes out")
    }

    @Test
    fun `the ledger's changes are watched`() = runTest {
        val sync = syncing()
        val changes = MutableSharedFlow<ULong>()
        sync.watch(changes)
        runCurrent()
        changes.emit(1u)
        pastTheWait()
        assertEquals(1, calls.syncs)
    }

    @Test
    fun `coming to the front syncs, unless a sync just ended`() = runTest {
        val sync = syncing()
        sync.foregrounded()
        runCurrent()
        assertEquals(1, calls.syncs)
        advanceTimeBy(FOREGROUND_GAP.toMillis() - 1)
        sync.foregrounded()
        runCurrent()
        assertEquals(1, calls.syncs, "a turned screen is not a reason to sync")
        advanceTimeBy(2)
        sync.foregrounded()
        runCurrent()
        assertEquals(2, calls.syncs)
        assertEquals(listOf(false, false), access.asked)
    }

    @Test
    fun `leaving forgets the last sync and any prompt`() = runTest {
        access.silently = TokenResult.NeedsSignIn
        val sync = syncing()
        sync.sync(isInteractive = false)
        sync.forget()
        assertEquals(SyncStatus(), sync.status.value)
    }

    @Test
    fun `a sync's own incoming rows do not start another`() = runTest {
        val gate = CompletableDeferred<Unit>()
        calls.syncGate = gate
        val sync = syncing()
        sync.syncNow()
        runCurrent()
        assertTrue(sync.status.value.isRunning)
        // The rows the sync applies are published while it runs, as a change like any other.
        sync.changed(3u)
        revision = 3u
        gate.complete(Unit)
        runCurrent()
        assertFalse(sync.status.value.isRunning)
        pastTheWait()
        assertEquals(1, calls.syncs)
    }

    @Test
    fun `a change past what the sync covered still goes out after the wait`() = runTest {
        val gate = CompletableDeferred<Unit>()
        calls.syncGate = gate
        val sync = syncing()
        sync.syncNow()
        runCurrent()
        sync.changed(4u)
        revision = 3u
        gate.complete(Unit)
        runCurrent()
        pastTheWait()
        assertEquals(2, calls.syncs)
    }

    @Test
    fun `only changes to synced tables count`() {
        assertTrue(isSyncedChange(listOf(ChangedTable.TRANSACTIONS)))
        assertTrue(isSyncedChange(listOf(ChangedTable.INBOX_ITEMS, ChangedTable.BUDGETS)))
        assertFalse(isSyncedChange(listOf(ChangedTable.INBOX_ITEMS)), "the inbox stays on this phone")
        assertFalse(isSyncedChange(emptyList()))
        assertEquals(ChangedTable.entries.toSet() - ChangedTable.INBOX_ITEMS, SYNCED_TABLES)
    }

    @Test
    fun `files out of reach offer the Picker and stop syncing until picked again`() = runTest {
        val sync = syncing()
        for (refusal in listOf(ShareException.NoAccess("f"), ShareException.Missing("f"))) {
            records.markPicked("folder-1")
            calls.failSync = refusal
            sync.sync(isInteractive = false)
            assertTrue(sync.status.value.offersPickAgain, "$refusal")
            assertFalse(records.isPicked("folder-1"), "$refusal forgets the pick")
        }
        val tried = calls.syncs
        sync.sync(isInteractive = false)
        assertEquals(tried, calls.syncs, "no automatic sync until the files are picked again")
        records.markPicked("folder-1")
        sync.sync(isInteractive = false)
        assertFalse(sync.status.value.offersPickAgain, "a good sync clears it")
        assertNull(sync.status.value.problem)
    }

    @Test
    fun `a slot too large keeps the pick and offers no Picker`() = runTest {
        val sync = syncing()
        calls.failSync = ShareException.SlotTooLarge("f")
        sync.sync(isInteractive = false)
        assertFalse(sync.status.value.offersPickAgain)
        assertTrue(records.isPicked("folder-1"))
        assertEquals(shareErrorText(ShareException.SlotTooLarge("f")), sync.status.value.problem)
    }

    @Test
    fun `other failures keep the pick`() = runTest {
        val sync = syncing()
        calls.failSync = ShareException.Busy()
        sync.sync(isInteractive = false)
        assertFalse(sync.status.value.offersPickAgain)
        assertTrue(records.isPicked("folder-1"))
    }
}
