package gh.moneytrack.app.ui

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.nio.file.Files
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking

class SavingTest {
    private val directory: File = Files.createTempDirectory("moneytrack-saving").toFile()
    private val made: File = directory.resolve("report.pdf").apply { writeText("the whole report") }

    @AfterTest
    fun cleanUp() {
        directory.deleteRecursively()
    }

    /** A document the test scripts: how opening, writing, closing and sizing go. */
    private class Scripted(
        val open: () -> OutputStream? = { ByteArrayOutputStream() },
        val size: () -> Long? = { 0L },
    ) : SavedDocument {
        var isDeleted = false

        override fun openEmptied(): OutputStream? = open()

        override fun sizeInBytes(): Long? = size()

        override fun delete(): Boolean {
            isDeleted = true
            return true
        }
    }

    /** A stream that fails on the [failOn] step. */
    private class Failing(private val failOn: String, private val failure: Exception = IOException("Drive went away")) : OutputStream() {
        override fun write(b: Int) {
            if (failOn == "write") throw failure
        }

        override fun write(b: ByteArray, off: Int, len: Int) {
            if (failOn == "write") throw failure
        }

        override fun close() {
            if (failOn == "close") throw failure
        }
    }

    private fun write(document: Scripted) = runBlocking { savingWith(document, "a report").write(made) }

    @Test
    fun `a file never written to is removed only when known to be empty`() {
        assertTrue(isSafeToRemoveUnwritten(0L))
        // A file the person picked to overwrite still holds what it held.
        assertFalse(isSafeToRemoveUnwritten(48_213L))
        // A provider that will not say is trusted with nothing.
        assertFalse(isSafeToRemoveUnwritten(null))
    }

    @Test
    fun `a write that goes through copies the file and removes nothing`() {
        val written = ByteArrayOutputStream()
        val document = Scripted(open = { written })

        write(document)

        assertEquals("the whole report", written.toString(Charsets.UTF_8))
        assertFalse(document.isDeleted)
    }

    @Test
    fun `a file picked to overwrite that would not open is kept`() {
        val document = Scripted(open = { throw IOException("refused") }, size = { 5_120L })

        val thrown = assertFailsWith<IOException> { write(document) }

        assertEquals("refused", thrown.message)
        assertFalse(document.isDeleted)
    }

    @Test
    fun `a new empty file that would not open is removed`() {
        val document = Scripted(open = { throw SecurityException("no access") }, size = { 0L })

        assertFailsWith<SecurityException> { write(document) }

        assertTrue(document.isDeleted)
    }

    @Test
    fun `no stream to write to is handled as a file that would not open`() {
        val kept = Scripted(open = { null }, size = { 5_120L })
        val removed = Scripted(open = { null }, size = { 0L })

        assertFailsWith<IOException> { write(kept) }
        assertFailsWith<IOException> { write(removed) }

        assertFalse(kept.isDeleted)
        assertTrue(removed.isDeleted)
    }

    @Test
    fun `a write that fails after opening removes the part-written file and says why`() {
        // Size would say keep; it must not be asked, the file is already emptied.
        val document = Scripted(open = { Failing("write") }, size = { 5_120L })

        val thrown = assertFailsWith<IOException> { write(document) }

        assertEquals("Drive went away", thrown.message)
        assertTrue(document.isDeleted)
    }

    @Test
    fun `a close that fails removes the file too`() {
        val document = Scripted(open = { Failing("close") }, size = { 5_120L })

        assertFailsWith<IOException> { write(document) }

        assertTrue(document.isDeleted)
    }

    @Test
    fun `a cancellation after opening still removes the emptied file and stays a cancellation`() {
        val document = Scripted(open = { Failing("write", CancellationException("left the screen")) })

        assertFailsWith<CancellationException> { write(document) }

        assertTrue(document.isDeleted)
    }

    @Test
    fun `a size the provider refuses to give keeps the file, and the reason the write failed is kept`() {
        val document = Scripted(open = { throw IOException("refused") }, size = { throw IllegalStateException("no size column") })

        val thrown = assertFailsWith<IOException> { write(document) }

        assertEquals("refused", thrown.message)
        assertFalse(document.isDeleted)
    }

    @Test
    fun `discarding when nothing was written follows the same rule`() = runBlocking {
        val picked = Scripted(size = { 5_120L })
        val fresh = Scripted(size = { 0L })

        savingWith(picked, "a backup").discardIfEmpty()
        savingWith(fresh, "a backup").discardIfEmpty()

        assertFalse(picked.isDeleted)
        assertTrue(fresh.isDeleted)
    }
}
