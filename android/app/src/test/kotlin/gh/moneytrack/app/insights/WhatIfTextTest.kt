package gh.moneytrack.app.insights

import gh.moneytrack.app.TestLedger
import java.time.Instant
import java.time.ZoneId
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.coroutines.test.runTest
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.TxStatus
import uniffi.mt_ffi.WhatIfDto
import uniffi.mt_ffi.WhatIfKind
import uniffi.mt_ffi.WhatIfSuggestionDto

class WhatIfTextTest {
    private val testLedger = TestLedger()
    private val zone = ZoneId.of("Africa/Accra")
    private val now = Instant.parse("2026-11-10T09:00:00Z")

    @AfterTest
    fun cleanUp() = testLedger.delete()

    @Test
    fun `paying after payday names the new day and the income it follows`() = runTest {
        val ledger = testLedger.open()
        val wallet = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        ledger.record(accountId = wallet.id, direction = Direction.OUT, minorUnits = 15_000, currency = "GHS", label = "Rent", bookedAt = Instant.parse("2026-11-20T09:00:00Z"), status = TxStatus.PENDING)
        ledger.record(accountId = wallet.id, direction = Direction.IN, minorUnits = 30_000, currency = "GHS", label = "Salary", bookedAt = Instant.parse("2026-11-25T09:00:00Z"), status = TxStatus.PENDING)

        val lines = whatIfLines(ledger.whatIfSuggestions(now, 30), emptyList(), now, zone)

        val payAfter = lines.first { it.id.startsWith("pay-after:") }
        assertEquals("Pay rent on 26 Nov", payAfter.title)
        assertEquals("After salary instead of the 20th", payAfter.sub)
    }

    @Test
    fun `pausing says this month only when the row falls in it`() = runTest {
        val ledger = testLedger.open()
        val wallet = ledger.openAccount("Wallet", AccountKind.MOMO, "GHS", 10_000)
        val dstv = ledger.record(accountId = wallet.id, direction = Direction.OUT, minorUnits = 16_000, currency = "GHS", label = "DStv", bookedAt = Instant.parse("2026-11-26T09:00:00Z"), status = TxStatus.PENDING)
        val gym = ledger.record(accountId = wallet.id, direction = Direction.OUT, minorUnits = 25_000, currency = "GHS", label = "Gym", bookedAt = Instant.parse("2026-12-03T09:00:00Z"), status = TxStatus.PENDING)
        val suggestions = listOf(dstv, gym).map {
            WhatIfSuggestionDto(kind = WhatIfKind.SKIP, transaction = it, income = null, categoryId = null, whatIf = WhatIfDto.Skip(it.id))
        }

        val lines = whatIfLines(suggestions, emptyList(), now, zone)

        assertEquals(listOf("Pause DStv this month", "Pause Gym in December"), lines.map { it.title })
        assertEquals(listOf("Saves 160.00 on 26 Nov", "Saves 250.00 on 3 Dec"), lines.map { it.sub })
    }

    @Test
    fun `spending less names the category it costs, or says it plainly`() = runTest {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val category = ledger.categories().first()
        val suggestion = WhatIfSuggestionDto(
            kind = WhatIfKind.SPEND_LESS,
            transaction = null,
            income = null,
            categoryId = category.id,
            whatIf = WhatIfDto.SpendLess(accountId = "momo", perDay = MoneyDto(2_000, "GHS")),
        )

        val named = whatIfLines(listOf(suggestion), listOf(category), now, zone).single()
        val unnamed = whatIfLines(listOf(suggestion), emptyList(), now, zone).single()

        assertEquals("Spend 20 less a day", named.title)
        assertEquals("About what ${runningText(category.name)} costs you", named.sub)
        assertEquals("Every day in this range", unnamed.sub)
    }

    @Test
    fun `a suggestion missing what it needs is left out`() {
        val broken = WhatIfSuggestionDto(kind = WhatIfKind.PAY_AFTER, transaction = null, income = null, categoryId = null, whatIf = WhatIfDto.Skip("x"))

        assertTrue(whatIfLines(listOf(broken), emptyList(), now, zone).isEmpty())
    }

    @Test
    fun `labels keep their capitals when they are names`() {
        assertEquals("rent", runningText("Rent"))
        assertEquals("DStv", runningText("DStv"))
        assertEquals("GCB salary", runningText("GCB salary"))
        assertEquals("r", runningText("R"))
        assertEquals("", runningText(""))
    }

    @Test
    fun `days read as english ordinals`() {
        assertEquals(listOf("1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd", "31st"), listOf(1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 31).map(::ordinal))
    }
}
