package gh.moneytrack.app

import java.io.IOException
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield

class CleanupTest {
    @Test
    fun `work that succeeds is returned and nothing is cleaned up`() = runBlocking {
        var cleaned = false
        val result = cleaningUpOnFailure(cleanup = { cleaned = true }) { 42 }
        assertEquals(42, result)
        assertFalse(cleaned)
    }

    @Test
    fun `work that fails is cleaned up after and its failure is the one thrown`() = runBlocking {
        val failure = IOException("could not write the categories")
        var cleaned = false
        val thrown = assertFailsWith<IOException> {
            cleaningUpOnFailure(cleanup = { cleaned = true }) { throw failure }
        }
        assertEquals(failure.message, thrown.message)
        assertTrue(cleaned)
    }

    @Test
    fun `a cleanup that also fails is attached, not put in place of the reason`() = runBlocking {
        val failure = IOException("could not write the categories")
        val alsoFailed = IllegalStateException("would not close")
        val thrown = assertFailsWith<IOException> {
            cleaningUpOnFailure(cleanup = { throw alsoFailed }) { throw failure }
        }
        assertEquals(failure.message, thrown.message)
        // By type and message: coroutines may copy an exception to add the caller's stack.
        val attached = thrown.suppressed.single()
        assertTrue(attached is IllegalStateException)
        assertEquals(alsoFailed.message, attached.message)
    }

    @Test
    fun `a cancelled caller still cleans up, and stays cancelled even if the cleanup fails`() = runBlocking {
        val started = CompletableDeferred<Unit>()
        var cleanupFinished = false
        val opening = async {
            cleaningUpOnFailure(
                cleanup = {
                    // Suspends: a cleanup that cancellation could stop would never get past here.
                    delay(10)
                    cleanupFinished = true
                    throw IllegalStateException("would not close")
                },
            ) {
                started.complete(Unit)
                delay(10_000)
            }
        }
        started.await()
        yield()
        opening.cancel()

        assertFailsWith<CancellationException> { opening.await() }
        assertTrue(cleanupFinished)
    }

    @Test
    fun `a cleanup that rethrows the very same failure still lets that failure through`() = runBlocking {
        val failure = IOException("could not write the categories")
        val thrown = assertFailsWith<IOException> {
            cleaningUpOnFailure(cleanup = { throw failure }) { throw failure }
        }
        assertEquals(failure.message, thrown.message)
    }
}
