package gh.moneytrack.app

import gh.moneytrack.core.Ledger
import gh.moneytrack.core.LedgerKey
import java.io.File
import java.nio.file.Files

/**
 * A real encrypted ledger in a temporary directory, the same Rust a handset runs. Close it
 * with [delete] in an `@AfterTest`.
 */
class TestLedger {
    private val directory: File = Files.createTempDirectory("moneytrack-app").toFile()

    suspend fun open(): Ledger = Ledger.open(directory.resolve("ledger.db"), ByteArray(LedgerKey.BYTE_COUNT) { 3 })

    fun delete() {
        directory.deleteRecursively()
    }
}
