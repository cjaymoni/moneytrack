package gh.moneytrack.app.reports

import java.time.LocalDate
import java.time.YearMonth
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import uniffi.mt_ffi.BreakdownDto
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.LineDto
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.PartDto
import uniffi.mt_ffi.ReportDto
import uniffi.mt_ffi.ReportRowDto
import uniffi.mt_ffi.ReportSectionDto
import uniffi.mt_ffi.ShareDto
import uniffi.mt_ffi.SideDto

class ReportLayoutTest {
    /** Every character half its size wide: crude, but the layout only needs widths to agree. */
    private val widths = TextWidth { text, style -> text.codePointCount(0, text.length) * style.size * 0.5f }
    private val november = ReportChoice(PeriodKind.MONTH, YearMonth.of(2026, 11), ReportFormat.PDF).period
    private val madeOn = LocalDate.of(2026, 12, 5)

    private fun ghs(minor: Long) = MoneyDto(minor, "GHS")

    private val nothing = ShareDto(0u, "0%")

    private fun side(total: Long, vararg lines: LineDto) = SideDto(ghs(total), lines.toList())

    private fun line(name: String?, total: Long, share: String, children: List<PartDto> = emptyList(), own: Long = total) =
        LineDto(name?.let { "id-$it" }, name, ghs(total), ShareDto(0u, share), ghs(own), nothing, children)

    private fun breakdown(spending: SideDto, income: SideDto, net: Long, currency: String = "GHS") =
        BreakdownDto(currency, "2026-11-01", "2026-11-30", spending, income, MoneyDto(net, currency))

    private fun row(
        label: String,
        minor: Long,
        day: Int = 3,
        direction: Direction = Direction.OUT,
        account: String = "Wallet",
        category: String? = "Transport",
        counterparty: String? = null,
        note: String? = null,
        isTransfer: Boolean = false,
    ) = ReportRowDto("2026-11-%02d".format(day), account, label, counterparty, category, direction, ghs(minor), isTransfer, note)

    private fun report(vararg sections: ReportSectionDto) = ReportDto("2026-11-01", "2026-11-30", sections.toList())

    private fun texts(page: LaidOutPage) = page.items.filterIsInstance<PageItem.Text>()

    private fun allTexts(pages: List<LaidOutPage>) = pages.flatMap(::texts).map { it.text }

    private fun oneMonth(rows: List<ReportRowDto>) = ReportSectionDto(
        breakdown(
            spending = side(7_500, line("Transport", 7_500, "100%")),
            income = side(400_000, line(null, 400_000, "100%")),
            net = 392_500,
        ),
        rows,
    )

    @Test
    fun `a period with nothing in it is one page that says so`() {
        val pages = layOutReport(report(), november, madeOn, widths)

        assertEquals(1, pages.size)
        val words = allTexts(pages)
        assertEquals("Moneytrack report", words.first())
        assertTrue("November 2026" in words)
        assertTrue("1 November 2026 to 30 November 2026 · Made on 5 December 2026" in words)
        assertTrue(NOTHING_RECORDED in words)
        assertTrue("Page 1 of 1" in words)
    }

    @Test
    fun `a month lists its totals, its categories and every row in order`() {
        val rows = listOf(
            row("Salary", 400_000, day = 1, direction = Direction.IN, category = null),
            row("Trotro", 7_500, day = 3, counterparty = "Kaneshie"),
        )
        val words = allTexts(layOutReport(report(oneMonth(rows)), november, madeOn, widths))

        assertTrue("Summary" in words)
        assertEquals(listOf("Money in", "4,000.00"), words.dropWhile { it != "Money in" }.take(2))
        assertEquals(listOf("Money out", "75.00"), words.dropWhile { it != "Money out" }.take(2))
        assertEquals(listOf("Net", "3,925.00"), words.dropWhile { it != "Net" }.take(2))
        assertTrue("Spending by category" in words)
        assertTrue(NO_CATEGORY in words, "an uncategorised income line is named as the Spending screen names it")
        val table = words.dropWhile { it != "Amount" }.drop(1)
        assertEquals(listOf("1 Nov", "Salary", "", "Wallet", "+4,000.00"), table.take(5))
        assertEquals(listOf("3 Nov", "Trotro · Kaneshie", "Transport", "Wallet", "−75.00"), table.drop(5).take(5))
        assertFalse(TRANSFERS_NOTE in words, "no transfer, so no note about them")
    }

    @Test
    fun `a transfer is listed, marked, and explained under the table`() {
        val rows = listOf(row("To savings", 50_000, category = null, isTransfer = true))
        val words = allTexts(layOutReport(report(oneMonth(rows)), november, madeOn, widths))

        assertEquals(listOf("To savings", "Transfer"), words.dropWhile { it != "To savings" }.take(2))
        assertTrue(TRANSFERS_NOTE in words)
    }

    @Test
    fun `a section of transfers alone says nothing was counted`() {
        val onlyMoves = ReportSectionDto(
            breakdown(side(0), side(0), 0),
            listOf(row("To savings", 50_000, category = null, isTransfer = true)),
        )
        val words = allTexts(layOutReport(report(onlyMoves), november, madeOn, widths))

        assertTrue(ONLY_TRANSFERS in words)
        assertFalse("Spending by category" in words)
    }

    @Test
    fun `a child category is listed under its parent, with the parent's own share beside it`() {
        val food = line(
            "Food", 10_000, "100%",
            children = listOf(PartDto("id-lunch", "Lunch", ghs(6_000), ShareDto(0u, "60%"))),
            own = 4_000,
        )
        val section = ReportSectionDto(breakdown(side(10_000, food), side(0), -10_000), listOf(row("Waakye", 10_000)))
        val words = allTexts(layOutReport(report(section), november, madeOn, widths))

        assertEquals(listOf("Food", "100%", "100.00", "Lunch", "60%", "60.00", "Food, other"), words.dropWhile { it != "Food" }.take(7))
    }

    @Test
    fun `two currencies get a section each, named by currency`() {
        val dollars = ReportSectionDto(
            breakdown(side(1_000), side(0), -1_000, currency = "USD"),
            listOf(row("Domain", 1_000).copy(amount = MoneyDto(1_000, "USD"))),
        )
        val words = allTexts(layOutReport(report(oneMonth(listOf(row("Trotro", 7_500))), dollars), november, madeOn, widths))

        assertTrue("In GHS" in words)
        assertTrue("In USD" in words)
        assertFalse("Summary" in words)
    }

    @Test
    fun `a long month runs onto more pages, each numbered, each table headed, none past the footer`() {
        val rows = (1..200).map { index -> row("Fare $index", 100L * index, day = 1 + index % 28) }
        val pages = layOutReport(report(oneMonth(rows)), november, madeOn, widths)

        assertTrue(pages.size >= 3, "200 rows should need several pages, got ${pages.size}")
        val bottom = PAGE_HEIGHT - PAGE_MARGIN
        pages.forEachIndexed { index, page ->
            val words = texts(page)
            assertTrue(words.any { it.text == "Page ${index + 1} of ${pages.size}" })
            words.forEach { assertTrue(it.baseline <= bottom, "“${it.text}” on page ${index + 1} is below the footer line") }
            page.items.filterIsInstance<PageItem.Rule>().forEach { assertTrue(it.y <= bottom) }
            if (index > 0) assertTrue(words.any { it.text == "Description" }, "page ${index + 1} continues the table without its headings")
        }
        // Every row is there, once, in order.
        val labels = allTexts(pages).filter { it.startsWith("Fare ") }
        assertEquals(rows.map { it.label }, labels)
    }

    @Test
    fun `nothing on a full page overlaps the footer's lines`() {
        val rows = (1..60).map { index -> row("Fare $index", 100, note = if (index % 3 == 0) "Paid in coins" else null) }
        val pages = layOutReport(report(oneMonth(rows)), november, madeOn, widths)
        val footerTop = PAGE_HEIGHT - PAGE_MARGIN - 24f
        pages.forEach { page ->
            texts(page).filterNot { it.text.startsWith("Page ") || it.text.startsWith("Moneytrack · ") }
                .forEach { assertTrue(it.baseline <= footerTop, "“${it.text}” sits in the footer") }
        }
    }

    @Test
    fun `a long description is cut to its column, and an amount never is`() {
        val longLabel = "Payment to a merchant whose name goes on and on and on well past any column".repeat(2)
        // Near the largest amount the store holds: wider than its column, so Account must give way.
        val rows = listOf(row(longLabel, 922_337_203_685_477_580L, account = "My very long savings account name"))
        val words = texts(layOutReport(report(oneMonth(rows)), november, madeOn, widths).first())

        val description = words.first { it.text.startsWith("Payment to") }
        assertTrue(description.text.endsWith("…"))
        val amount = words.first { it.text.startsWith("−") }
        assertEquals("−9,223,372,036,854,775.80", amount.text)
        assertTrue(widths.of(amount.text, amount.style) > 78f, "the amount must be wider than its column for this test to mean anything")
        val account = words.first { it.text.startsWith("My very") }
        assertTrue(account.text.endsWith("…"))
        // The account ends before the wide amount begins.
        val accountEnds = account.x + widths.of(account.text, account.style)
        val amountBegins = amount.x - widths.of(amount.text, amount.style)
        assertTrue(accountEnds <= amountBegins, "account runs to $accountEnds, amount starts at $amountBegins")
    }

    @Test
    fun `a note goes under its row's description`() {
        val rows = listOf(row("Trotro", 500, note = "Paid for two"))
        val words = texts(layOutReport(report(oneMonth(rows)), november, madeOn, widths).first())

        val label = words.first { it.text == "Trotro" }
        val note = words.first { it.text == "Paid for two" }
        assertEquals(label.x, note.x)
        assertTrue(note.baseline > label.baseline)
        assertTrue(note.isMuted)
    }

    @Test
    fun `fitting text keeps what fits, flattens line breaks and never splits a character`() {
        assertEquals("Kenkey", fitted("Kenkey", TextStyle.BODY, 100f, widths))
        assertEquals("two lines", fitted("two\n  lines", TextStyle.BODY, 100f, widths))
        // 4.5 points a character: 10 fit in 45, so nine and the ellipsis.
        assertEquals("abcdefghi…", fitted("abcdefghijklmnop", TextStyle.BODY, 45f, widths))
        // Emoji are two UTF-16 units; a cut between them would draw a broken glyph.
        val cut = fitted("😀😀😀😀😀😀😀😀😀😀😀😀", TextStyle.BODY, 45f, widths)
        assertEquals("😀".repeat(9) + "…", cut)
        // An e and its combining accent are one character: cut before both, never between.
        val accents = "e\u0301".repeat(12)
        val accentCut = fitted(accents, TextStyle.BODY, 45f, widths)
        assertTrue(accentCut.endsWith("…"))
        assertTrue(accentCut.removeSuffix("…").chunked(2).all { it == "e\u0301" }, "split an accent: $accentCut")
        // Flags and joined emoji are whole characters on a phone, where BreakIterator is ICU's;
        // the JDK 17 these tests run on predates that, so they are checked on the device only.
        assertEquals("…", fitted("Kenkey", TextStyle.BODY, 1f, widths))
        assertEquals("", fitted("   ", TextStyle.BODY, 100f, widths))
    }
}
