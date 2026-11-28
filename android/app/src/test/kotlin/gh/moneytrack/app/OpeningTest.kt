package gh.moneytrack.app

import gh.moneytrack.core.Ledger
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertSame
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.runBlocking

class OpeningTest {
    private val testLedger = TestLedger()

    @AfterTest
    fun cleanUp() = testLedger.delete()

    @Test
    fun `an open ledger is handed to the screens`() = runBlocking {
        val ledger = testLedger.open()

        val opened = awaitOpened(CompletableDeferred(ledger))

        assertSame(ledger, (opened as Opened.Open).ledger)
    }

    @Test
    fun `a ledger that will not open says why`() = runBlocking {
        val opening = CompletableDeferred<Ledger>().apply { completeExceptionally(IllegalStateException("the key does not open this file")) }

        assertEquals(Opened.Refused("the key does not open this file"), awaitOpened(opening))
    }

    @Test
    fun `a failure with no message is still named`() = runBlocking {
        val opening = CompletableDeferred<Ledger>().apply { completeExceptionally(IllegalStateException()) }

        assertEquals(Opened.Refused("IllegalStateException"), awaitOpened(opening))
    }
}
