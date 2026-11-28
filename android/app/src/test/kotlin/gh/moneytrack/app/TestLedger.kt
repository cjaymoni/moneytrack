package gh.moneytrack.app

import gh.moneytrack.core.Ledger
import gh.moneytrack.core.LedgerKey
import java.io.File
import java.nio.file.Files

/**
 * A real encrypted ledger in a temporary directory, the same Rust a handset runs. Call
 * [delete] in an `@AfterTest`: it closes every ledger opened here, then removes the files.
 */
class TestLedger {
    private val directory: File = Files.createTempDirectory("moneytrack-app").toFile()
    private val opened = mutableListOf<Ledger>()

    suspend fun open(): Ledger =
        Ledger.open(directory.resolve("ledger.db"), ByteArray(LedgerKey.BYTE_COUNT) { 3 }).also { opened += it }

    fun delete() {
        // Closing twice is harmless, so a test that closed its ledger on purpose is fine here.
        opened.forEach(Ledger::close)
        directory.deleteRecursively()
    }
}
