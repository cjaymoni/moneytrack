package gh.moneytrack.app.reports

import gh.moneytrack.app.ui.balanceText
import gh.moneytrack.app.ui.signedText
import java.text.BreakIterator
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.LineDto
import uniffi.mt_ffi.ReportDto
import uniffi.mt_ffi.ReportRowDto
import uniffi.mt_ffi.ReportSectionDto
import uniffi.mt_ffi.SideDto

// Where every word of a PDF report goes, worked out without a canvas.
//
// The layout is plain data (text at a point, a rule across) so it can be checked on the
// JVM: what is on which page, that nothing runs off the bottom, that a long payee is cut
// rather than drawn over the amount. Drawing it is ReportPdf.kt's, and is only that.
// Every figure is Rust's: this file places them and adds the thousands commas.

/** An A4 page in PDF points, 1/72 inch. */
const val PAGE_WIDTH = 595f
const val PAGE_HEIGHT = 842f

/** The space left clear at every edge. */
const val PAGE_MARGIN = 48f

/** Said when a period has no rows at all. */
const val NOTHING_RECORDED = "Nothing was recorded in this period."

/** Said under a table that lists a move between the person's own accounts. */
const val TRANSFERS_NOTE = "Moves between your own accounts are listed but not counted in the totals."

/** Said for a section whose rows are all such moves. */
const val ONLY_TRANSFERS = "Only moves between your own accounts: nothing counted as spending or income."

/** Shown for a breakdown line with no category, as the Spending screen shows it. */
const val NO_CATEGORY = "No category"

/** The transactions table's column headings. */
val TABLE_HEADINGS = listOf("Date", "Description", "Category", "Account", "Amount")

private const val ELLIPSIS = "…"
private const val FOOTER_HEIGHT = 24f
private const val GAP = 8f
private const val INDENT = 14f
private const val COLUMN_GAP = 8f
private const val DATE_WIDTH = 46f
private const val CATEGORY_WIDTH = 96f
private const val ACCOUNT_WIDTH = 78f
private const val AMOUNT_WIDTH = 78f

private val ROW_DATE = DateTimeFormatter.ofPattern("d MMM", Locale.UK)
private val LONG_DAY = DateTimeFormatter.ofPattern("d MMMM yyyy", Locale.UK)

/** The few kinds of text on a report, each one size and weight. */
enum class TextStyle(val size: Float, val isBold: Boolean) {
    TITLE(18f, true),
    HEADING(12f, true),
    LABEL(9f, true),
    BODY(9f, false),
    SMALL(7.5f, false),
}

/** Measures text as the drawing will draw it. */
fun interface TextWidth {
    fun of(text: String, style: TextStyle): Float
}

/** One thing drawn on a page. Coordinates are points from the page's top left. */
sealed interface PageItem {
    /** [x] is where the text starts, or where it ends if [isEndAligned]; [baseline] is its foot. */
    data class Text(
        val text: String,
        val x: Float,
        val baseline: Float,
        val style: TextStyle,
        val isEndAligned: Boolean = false,
        val isMuted: Boolean = false,
    ) : PageItem

    /** A horizontal line from [fromX] to [toX]; a strong one heads a list. */
    data class Rule(val fromX: Float, val toX: Float, val y: Float, val isStrong: Boolean) : PageItem
}

/** One page, in drawing order. */
data class LaidOutPage(val items: List<PageItem>)

/**
 * Lays out [report] on [period] as A4 pages: a title, then for each currency its totals,
 * its categories and every row, then a footer on each page with its number.
 *
 * @param madeOn the date written under the title.
 * @param widths measures text as the drawing will.
 */
fun layOutReport(report: ReportDto, period: ReportPeriod, madeOn: LocalDate, widths: TextWidth): List<LaidOutPage> {
    val pages = PageFlow(widths)
    pages.title(period, madeOn)
    if (report.sections.isEmpty()) pages.paragraph(NOTHING_RECORDED)
    report.sections.forEach { section -> pages.section(section, isOnlyOne = report.sections.size == 1) }
    return pages.finish(period)
}

/** The line height for [style]: the size and a little air. */
private fun lineHeight(style: TextStyle): Float = style.size * 1.5f

private val WHITESPACE = Regex("""\s+""")

/**
 * Cuts [text] to fit [width], ending it with an ellipsis. Cuts fall only between whole
 * characters as a reader sees them, so an accent, a flag or a joined emoji is never split
 * into a broken glyph. On Android [BreakIterator] is ICU's and knows all three; a JDK
 * before 20 knows accents but not flags or joined emoji.
 */
internal fun fitted(text: String, style: TextStyle, width: Float, widths: TextWidth): String {
    val flat = text.replace(WHITESPACE, " ").trim()
    if (widths.of(flat, style) <= width) return flat
    val boundaries = characterBoundaries(flat)
    // The most whole characters that still fit with the ellipsis, found by halving.
    var low = 0
    var high = boundaries.size - 1
    while (low < high) {
        val middle = (low + high + 1) / 2
        if (widths.of(flat.substring(0, boundaries[middle]) + ELLIPSIS, style) <= width) low = middle else high = middle - 1
    }
    return if (low == 0) ELLIPSIS else flat.substring(0, boundaries[low]).trimEnd() + ELLIPSIS
}

/** The offsets in [text] that fall between whole characters, 0 and its length included. */
private fun characterBoundaries(text: String): List<Int> {
    val characters = BreakIterator.getCharacterInstance(Locale.ROOT)
    characters.setText(text)
    return generateSequence(characters.first()) { characters.next().takeIf { it != BreakIterator.DONE } }.toList()
}

/**
 * Places lines down the page and starts a new one when the next would reach the footer.
 * A table's heading row is drawn again at the top of each page it continues onto.
 */
private class PageFlow(private val widths: TextWidth) {
    private val left = PAGE_MARGIN
    private val right = PAGE_WIDTH - PAGE_MARGIN
    private val bottom = PAGE_HEIGHT - PAGE_MARGIN - FOOTER_HEIGHT
    private val pages = mutableListOf<MutableList<PageItem>>(mutableListOf())
    private var top = PAGE_MARGIN

    /** Drawn after a page break while a table is under way. */
    private var continuedHeading: (() -> Unit)? = null

    private val items get() = pages.last()

    /** Makes room for a line [height] tall, moving to a new page if it would not fit. */
    private fun room(height: Float) {
        if (top + height <= bottom) return
        pages += mutableListOf<PageItem>()
        top = PAGE_MARGIN
        continuedHeading?.invoke()
    }

    /** The baseline that centres [style]'s capitals in a line [height] tall starting at [top]. */
    private fun baseline(style: TextStyle, height: Float) = top + (height + style.size * CAP_HEIGHT) / 2

    private fun text(value: String, x: Float, style: TextStyle, height: Float, isEndAligned: Boolean = false, isMuted: Boolean = false) {
        items += PageItem.Text(value, x, baseline(style, height), style, isEndAligned, isMuted)
    }

    private fun rule(isStrong: Boolean, fromX: Float = left) {
        items += PageItem.Rule(fromX, right, top, isStrong)
    }

    private fun gap(height: Float = GAP) {
        top += height
    }

    fun title(period: ReportPeriod, madeOn: LocalDate) {
        line(TextStyle.TITLE) { height -> text("Moneytrack report", left, TextStyle.TITLE, height) }
        line(TextStyle.HEADING) { height -> text(period.title, left, TextStyle.HEADING, height) }
        line(TextStyle.SMALL) { height ->
            val span = "${LONG_DAY.format(period.firstDay)} to ${LONG_DAY.format(period.lastDay)}"
            text("$span · Made on ${LONG_DAY.format(madeOn)}", left, TextStyle.SMALL, height, isMuted = true)
        }
        gap(GAP * 2)
    }

    fun paragraph(value: String) {
        line(TextStyle.BODY) { height -> text(fitted(value, TextStyle.BODY, right - left, widths), left, TextStyle.BODY, height) }
    }

    fun section(section: ReportSectionDto, isOnlyOne: Boolean) {
        val breakdown = section.breakdown
        // The heading and its three figures stay together.
        room(lineHeight(TextStyle.HEADING) + lineHeight(TextStyle.BODY) * 2 + lineHeight(TextStyle.LABEL))
        line(TextStyle.HEADING) { height ->
            text(if (isOnlyOne) "Summary" else "In ${breakdown.currency}", left, TextStyle.HEADING, height)
        }
        rule(isStrong = true)
        figure("Money in", balanceText(breakdown.income.total))
        figure("Money out", balanceText(breakdown.spending.total))
        figure("Net", balanceText(breakdown.net), isBold = true)
        gap(GAP * 2)

        val sides = listOf("Spending by category" to breakdown.spending, "Income by category" to breakdown.income)
            .filter { (_, side) -> side.lines.isNotEmpty() }
        if (sides.isEmpty()) {
            paragraph(ONLY_TRANSFERS)
            gap(GAP * 2)
        }
        sides.forEach { (title, side) -> side(title, side) }
        transactions(section.rows)
    }

    /** A labelled figure: a summary line. */
    private fun figure(label: String, amount: String, isBold: Boolean = false) {
        val style = if (isBold) TextStyle.LABEL else TextStyle.BODY
        line(style) { height ->
            text(label, left, style, height)
            text(amount, right, style, height, isEndAligned = true)
        }
        rule(isStrong = false)
    }

    private fun side(title: String, side: SideDto) {
        room(lineHeight(TextStyle.LABEL) + lineHeight(TextStyle.BODY))
        line(TextStyle.LABEL) { height ->
            text(title, left, TextStyle.LABEL, height)
            text(balanceText(side.total), right, TextStyle.LABEL, height, isEndAligned = true)
        }
        rule(isStrong = true)
        side.lines.forEach(::category)
        gap(GAP * 2)
    }

    /** A category's line, then its children's, indented, as the Spending screen lists them. */
    private fun category(line: LineDto) {
        share(line.name ?: NO_CATEGORY, line.share.label, balanceText(line.total), indent = 0f, isMuted = line.categoryId == null)
        line.children.forEach { child -> share(child.name, child.share.label, balanceText(child.total), indent = INDENT) }
        // A parent's own filings sit beside its children, so the children add up to it.
        if (line.children.isNotEmpty() && line.own.minorUnits != 0L) {
            share("${line.name}, other", line.ownShare.label, balanceText(line.own), indent = INDENT)
        }
        rule(isStrong = false)
    }

    private fun share(name: String, share: String, amount: String, indent: Float, isMuted: Boolean = false) {
        // An amount is never cut: a wider one than the column pushes the share left.
        val amountWidth = maxOf(AMOUNT_WIDTH, widths.of(amount, TextStyle.BODY))
        val shareRight = right - amountWidth - COLUMN_GAP
        val nameWidth = shareRight - widths.of("100%", TextStyle.BODY) - COLUMN_GAP - (left + indent)
        line(TextStyle.BODY) { height ->
            text(fitted(name, TextStyle.BODY, nameWidth, widths), left + indent, TextStyle.BODY, height, isMuted = isMuted)
            text(share, shareRight, TextStyle.SMALL, height, isEndAligned = true, isMuted = true)
            text(amount, right, TextStyle.BODY, height, isEndAligned = true)
        }
    }

    private fun transactions(rows: List<ReportRowDto>) {
        // The title, the column headings and the first row stay together.
        room(lineHeight(TextStyle.LABEL) + lineHeight(TextStyle.SMALL) + lineHeight(TextStyle.BODY) + lineHeight(TextStyle.SMALL))
        line(TextStyle.LABEL) { height -> text("Transactions", left, TextStyle.LABEL, height) }
        val heading = {
            line(TextStyle.SMALL) { height ->
                TABLE_HEADINGS.forEachIndexed { index, title ->
                    val column = Column.entries[index]
                    text(title, column.x(left, right), TextStyle.SMALL, height, isEndAligned = column.isEndAligned, isMuted = true)
                }
            }
            rule(isStrong = true)
        }
        heading()
        continuedHeading = heading
        rows.forEach(::row)
        continuedHeading = null
        if (rows.any { it.isTransfer }) {
            gap(GAP / 2)
            line(TextStyle.SMALL) { height -> text(TRANSFERS_NOTE, left, TextStyle.SMALL, height, isMuted = true) }
        }
        gap(GAP * 3)
    }

    /** One transaction; a note goes on a muted second line under the description. */
    private fun row(row: ReportRowDto) {
        val description = listOfNotNull(row.label, row.counterparty?.takeIf { it.isNotBlank() }).joinToString(" · ")
        val category = when {
            row.isTransfer -> "Transfer"
            else -> row.category ?: ""
        }
        val note = row.note?.takeIf { it.isNotBlank() }
        val height = lineHeight(TextStyle.BODY) + if (note == null) 0f else lineHeight(TextStyle.SMALL)
        room(height)
        val single = lineHeight(TextStyle.BODY)
        val amount = signedText(row.amount, row.direction)
        // An amount is never cut: a wider one than its column takes the room from Account.
        val overflow = maxOf(0f, widths.of(amount, TextStyle.BODY) - AMOUNT_WIDTH)
        val cells = listOf(ROW_DATE.format(LocalDate.parse(row.date)), description, category, row.account, amount)
        Column.entries.forEachIndexed { index, column ->
            val space = column.width(left, right) - if (column == Column.ACCOUNT) overflow else 0f
            val value = if (column.isEndAligned) cells[index] else fitted(cells[index], TextStyle.BODY, space, widths)
            text(value, column.x(left, right), TextStyle.BODY, single, isEndAligned = column.isEndAligned, isMuted = row.isTransfer)
        }
        if (note != null) {
            top += single
            val noteColumn = Column.DESCRIPTION
            items += PageItem.Text(
                fitted(note, TextStyle.SMALL, noteColumn.width(left, right), widths),
                noteColumn.x(left, right),
                top + lineHeight(TextStyle.SMALL) * NOTE_BASELINE,
                TextStyle.SMALL,
                isMuted = true,
            )
            top += lineHeight(TextStyle.SMALL)
        } else {
            top += single
        }
        rule(isStrong = false)
    }

    /** One line of [style]: room for it, what [draw] puts on it, then the cursor below it. */
    private fun line(style: TextStyle, draw: (height: Float) -> Unit) {
        val height = lineHeight(style)
        room(height)
        draw(height)
        top += height
    }

    /** The pages, each with its footer: what the report is, and page n of m. */
    fun finish(period: ReportPeriod): List<LaidOutPage> {
        val count = pages.size
        val footerBaseline = PAGE_HEIGHT - PAGE_MARGIN
        return pages.mapIndexed { index, page ->
            LaidOutPage(
                page + listOf(
                    PageItem.Text("Moneytrack · ${period.title}", left, footerBaseline, TextStyle.SMALL, isMuted = true),
                    PageItem.Text("Page ${index + 1} of $count", right, footerBaseline, TextStyle.SMALL, isEndAligned = true, isMuted = true),
                ),
            )
        }
    }

    /** The transactions table's columns, left to right; Description takes what the rest leave. */
    private enum class Column(val fixedWidth: Float?, val isEndAligned: Boolean = false) {
        DATE(DATE_WIDTH),
        DESCRIPTION(null),
        CATEGORY(CATEGORY_WIDTH),
        ACCOUNT(ACCOUNT_WIDTH),
        AMOUNT(AMOUNT_WIDTH, isEndAligned = true),
        ;

        fun width(left: Float, right: Float): Float =
            fixedWidth ?: (right - left - entries.sumOf { (it.fixedWidth ?: 0f).toDouble() }.toFloat() - COLUMN_GAP * (entries.size - 1))

        /** Where text in this column is placed: its start, or its end if end-aligned. */
        fun x(left: Float, right: Float): Float {
            var start = left
            for (column in entries) {
                if (column == this) return if (isEndAligned) start + width(left, right) else start
                start += column.width(left, right) + COLUMN_GAP
            }
            error("$this is not among the columns")
        }
    }

    private companion object {
        /** Capital letters stand about this much of a font's size tall. */
        const val CAP_HEIGHT = 0.7f

        /** Where a note's baseline sits in its own line, from the top. */
        const val NOTE_BASELINE = 0.75f
    }
}
