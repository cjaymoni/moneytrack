package gh.moneytrack.app

import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking

class LedgerShutTest {
    private val phone = TestLedger()

    @AfterTest
    fun cleanUp() {
        phone.delete()
    }

    @Test
    fun `shutting a shut ledger says so, lets go of the handle, and attaches nothing`() = runBlocking {
        val ledger = phone.open()
        ledger.shut()

        // The second close is refused; letting go of the handle again is harmless and silent.
        val refused = assertFailsWith<Exception> { ledger.shut() }
        assertTrue(refused.suppressed.isEmpty(), "a harmless second release must not be reported: ${refused.suppressed.toList()}")

        assertFailsWith<Exception> { ledger.accounts() }
        Unit
    }
}
