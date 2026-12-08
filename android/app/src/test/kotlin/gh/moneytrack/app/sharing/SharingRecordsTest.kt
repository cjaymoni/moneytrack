package gh.moneytrack.app.sharing

import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class SharingRecordsTest {
    private val store = MapStore()
    private val records = SharingRecords(store)

    @Test
    fun `files are picked for one folder at a time`() {
        assertFalse(records.isPicked("folder-1"))
        records.markPicked("folder-1")
        assertTrue(records.isPicked("folder-1"))
        assertFalse(records.isPicked("folder-2"), "another ledger's files were never picked")
        records.markPicked("folder-2")
        assertFalse(records.isPicked("folder-1"))
    }

    @Test
    fun `the last sync is kept across launches`() {
        assertNull(records.lastSync())
        val last = LastSync(Instant.parse("2026-12-07T14:05:00Z"), listOf("Sent 1 change.", "Received 2 changes."))
        records.markPicked("folder-1")
        records.recordSync("folder-1", last)
        assertEquals(last, SharingRecords(store).lastSync())
    }

    @Test
    fun `a sync that said nothing reads back as nothing said`() {
        records.markPicked("folder-1")
        records.recordSync("folder-1", LastSync(Instant.EPOCH, emptyList()))
        assertEquals(LastSync(Instant.EPOCH, emptyList()), records.lastSync())
    }

    @Test
    fun `an unreadable time reads as no sync rather than a wrong one`() {
        store.values[SharingRecords.LAST_SYNC_AT_KEY] = "yesterday"
        assertNull(records.lastSync())
    }

    @Test
    fun `forgetting leaves nothing of the shared ledger and the rest alone`() {
        store.values["appearance"] = "dark"
        records.markPicked("folder-1")
        records.recordSync("folder-1", LastSync(Instant.EPOCH, listOf("Sent 1 change.")))
        records.forget()
        assertEquals(mapOf("appearance" to "dark"), store.values)
    }

    @Test
    fun `forgetting the pick keeps the last sync`() {
        val last = LastSync(Instant.EPOCH, listOf("Sent 1 change."))
        records.markPicked("folder-1")
        records.recordSync("folder-1", last)
        records.forgetPicked()
        assertFalse(records.isPicked("folder-1"))
        assertEquals(last, records.lastSync())
    }

    @Test
    fun `a sync that ends after its records were cleared writes nothing back`() {
        records.markPicked("folder-1")
        records.forget()
        val isKept = records.recordSync("folder-1", LastSync(Instant.EPOCH, listOf("Received 3 changes.")))
        assertFalse(isKept)
        assertNull(records.lastSync())
        assertEquals(emptyMap(), store.values)
    }

    @Test
    fun `a sync of another folder is not kept as this one's`() {
        records.markPicked("folder-2")
        records.recordSync("folder-1", LastSync(Instant.EPOCH, listOf("Received 3 changes.")))
        assertNull(records.lastSync())
    }
}
