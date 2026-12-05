package gh.moneytrack.app.reports

import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.pdf.PdfDocument
import java.io.File
import java.time.LocalDate
import uniffi.mt_ffi.ReportDto

/** Writes a report as a file, behind an interface so the flow can be tested without a canvas. */
fun interface ReportWriter {
    /** Writes [report] on [period] to [to]. */
    fun write(report: ReportDto, period: ReportPeriod, to: File)
}

/** Ink on white: a report is printed and read on paper as often as on a screen. */
private const val INK = 0xFF1A1A1A.toInt()
private const val MUTED = 0xFF6B6B6B.toInt()
private const val RULE = 0xFFD4D4D4.toInt()
private const val RULE_WEIGHT = 0.5f
private const val STRONG_RULE_WEIGHT = 0.9f

/**
 * Draws a report as an A4 PDF with the platform's own [PdfDocument]. Where everything goes
 * is [layOutReport]'s; this measures text for it and paints what it placed.
 *
 * @param madeOn the date written under the title.
 */
class PdfReportWriter(private val madeOn: () -> LocalDate) : ReportWriter {
    private val regular = Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL)
    private val bold = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)

    /** One paint per style, with figures of equal width so amounts line up. */
    private val paints: Map<TextStyle, Paint> = TextStyle.entries.associateWith { style ->
        Paint(Paint.ANTI_ALIAS_FLAG).apply {
            typeface = if (style.isBold) bold else regular
            textSize = style.size
            fontFeatureSettings = "tnum"
        }
    }

    private val rules = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }

    override fun write(report: ReportDto, period: ReportPeriod, to: File) {
        val pages = layOutReport(report, period, madeOn()) { text, style -> paints.getValue(style).measureText(text) }
        val document = PdfDocument()
        try {
            pages.forEachIndexed { index, laidOut ->
                val page = document.startPage(PdfDocument.PageInfo.Builder(PAGE_WIDTH.toInt(), PAGE_HEIGHT.toInt(), index + 1).create())
                laidOut.items.forEach { item -> draw(page, item) }
                document.finishPage(page)
            }
            to.outputStream().use(document::writeTo)
        } finally {
            document.close()
        }
    }

    private fun draw(page: PdfDocument.Page, item: PageItem) {
        val canvas = page.canvas
        when (item) {
            is PageItem.Text -> {
                val paint = paints.getValue(item.style)
                paint.color = if (item.isMuted) MUTED else INK
                paint.textAlign = if (item.isEndAligned) Paint.Align.RIGHT else Paint.Align.LEFT
                canvas.drawText(item.text, item.x, item.baseline, paint)
            }
            is PageItem.Rule -> {
                rules.color = if (item.isStrong) INK else RULE
                rules.strokeWidth = if (item.isStrong) STRONG_RULE_WEIGHT else RULE_WEIGHT
                canvas.drawLine(item.fromX, item.y, item.toX, item.y, rules)
            }
        }
    }
}
