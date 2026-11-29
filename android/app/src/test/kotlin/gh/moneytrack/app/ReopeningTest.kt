package gh.moneytrack.app

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertSame
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking

class ReopeningTest {
    @Test
    fun `an attempt that worked is shared, not repeated`() = runBlocking {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        var opens = 0
        val reopening = Reopening(scope) { ++opens }

        val first = reopening.current()
        assertEquals(1, first.await())
        assertSame(first, reopening.current())
        assertEquals(1, opens)
        scope.cancel()
    }

    @Test
    fun `an attempt that failed is replaced by a fresh one`() = runBlocking {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        var opens = 0
        val reopening = Reopening(scope) {
            opens += 1
            check(opens > 1) { "the Keystore is still locked" }
            "open"
        }

        assertFailsWith<IllegalStateException> { reopening.current().await() }
        assertEquals("open", reopening.current().await())
        assertEquals(2, opens)
        scope.cancel()
    }
}
