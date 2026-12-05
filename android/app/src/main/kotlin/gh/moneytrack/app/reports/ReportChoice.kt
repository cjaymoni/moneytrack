package gh.moneytrack.app.reports

import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * The earliest year a report can be asked for. Mobile money reached Ghana in 2009, so no
 * real ledger reaches back further than this; a floor stops "Earlier" walking to year one,
 * where the dates stop being ones the store will read.
 */
const val EARLIEST_REPORT_YEAR = 2000

/** How much a report covers. */
enum class PeriodKind(val label: String) {
    MONTH("Month"),
    YEAR("Year"),
}

/** What a report is saved as, and what the save dialog is told about it. */
enum class ReportFormat(val label: String, val mimeType: String, val extension: String, val help: String) {
    PDF("PDF", "application/pdf", "pdf", "To read, print or send. Totals by category, then every transaction."),
    CSV("CSV", "text/csv", "csv", "To open in a spreadsheet. One line per transaction."),
}

/** The local dates a report covers, both ends inclusive. */
data class ReportPeriod(val firstDay: LocalDate, val lastDay: LocalDate, val title: String, val fileStem: String)

private val MONTH_TITLE = DateTimeFormatter.ofPattern("MMMM yyyy", Locale.UK)

/**
 * The report a person is choosing: a month or a year, as a PDF or a CSV.
 *
 * [month] is held in both kinds, so switching to Year and back returns to the same month.
 * In Year it only says which year.
 */
data class ReportChoice(val kind: PeriodKind, val month: YearMonth, val format: ReportFormat) {
    /** The dates this choice covers. */
    val period: ReportPeriod
        get() = when (kind) {
            PeriodKind.MONTH -> ReportPeriod(month.atDay(1), month.atEndOfMonth(), MONTH_TITLE.format(month), "moneytrack-report-$month")
            PeriodKind.YEAR -> ReportPeriod(
                LocalDate.of(month.year, 1, 1),
                LocalDate.of(month.year, 12, 31),
                month.year.toString(),
                "moneytrack-report-${month.year}",
            )
        }

    /** The name the save dialog suggests. */
    val fileName: String
        get() = "${period.fileStem}.${format.extension}"

    /** Whether an earlier month or year can be chosen. */
    fun canGoEarlier(): Boolean = when (kind) {
        PeriodKind.MONTH -> month > YearMonth.of(EARLIEST_REPORT_YEAR, 1)
        PeriodKind.YEAR -> month.year > EARLIEST_REPORT_YEAR
    }

    /** Whether a later one can: never past the month, or year, [today] is in. */
    fun canGoLater(today: LocalDate): Boolean = when (kind) {
        PeriodKind.MONTH -> month < YearMonth.from(today)
        PeriodKind.YEAR -> month.year < today.year
    }

    /** One month or year back, or this choice if there is none earlier. */
    fun earlier(): ReportChoice = when {
        !canGoEarlier() -> this
        kind == PeriodKind.MONTH -> copy(month = month.minusMonths(1))
        else -> copy(month = month.minusYears(1))
    }

    /**
     * One month or year on, or this choice if that would pass [today]. A year step that
     * lands on this year keeps its month no later than this one, so switching back to Month
     * never shows a month that has not started.
     */
    fun later(today: LocalDate): ReportChoice = when {
        !canGoLater(today) -> this
        kind == PeriodKind.MONTH -> copy(month = month.plusMonths(1))
        else -> copy(month = minOf(month.plusYears(1), YearMonth.from(today)))
    }

    /** Whether this choice is one the screen could have offered on [today]. */
    fun isOffered(today: LocalDate): Boolean =
        month.year >= EARLIEST_REPORT_YEAR && month <= YearMonth.from(today)

    companion object {
        /** A month's PDF report, for [month] or this month if that has not started. */
        fun startingAt(month: YearMonth, today: LocalDate): ReportChoice {
            val latest = YearMonth.from(today)
            val earliest = YearMonth.of(EARLIEST_REPORT_YEAR, 1)
            return ReportChoice(PeriodKind.MONTH, month.coerceIn(earliest, latest), ReportFormat.PDF)
        }
    }
}
