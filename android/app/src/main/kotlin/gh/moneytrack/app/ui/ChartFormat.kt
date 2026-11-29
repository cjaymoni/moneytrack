package gh.moneytrack.app.ui

import java.time.Instant
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.MoneyDto

// The words and labels around the charts — the Kotlin twin of `web/src/ui/charts.ts` and
// the month helpers beside the web's breakdown screen. Nothing here measures money: a
// gridline's label is the amount Rust put there, with the pennies dropped when there are
// none to show.

private val MONTH_SHORT = DateTimeFormatter.ofPattern("MMM", Locale.UK)
private val MONTH_SHORT_YEAR = DateTimeFormatter.ofPattern("MMM yyyy", Locale.UK)
private val MONTH_LONG = DateTimeFormatter.ofPattern("MMMM yyyy", Locale.UK)
private val DAY_NAME = DateTimeFormatter.ofPattern("EEEE d MMMM", Locale.UK)
private val SHORT_DATE = DateTimeFormatter.ofPattern("d MMM", Locale.UK)

/** The days of a month that get a label under the day chart; the rest stay bare. */
private val LABELLED_DAYS = setOf(1, 5, 10, 15, 20, 25, 30)

/** Whole units with nothing after the point: `2000.00` reads `2,000` on an axis. */
private val WHOLE = Regex("""\.0+$""")

/** A gridline's label: the amount grouped, without a run of zeros after the point. */
fun tickLabel(amount: MoneyDto): String = balanceText(amount).replace(WHOLE, "")

/**
 * A month under its column: `Nov`. The year joins the first month shown and every January,
 * `Jan 2027`, so a run of months that crosses a new year says where it does.
 */
fun axisMonth(month: YearMonth, isFirst: Boolean): String =
    (if (isFirst || month.monthValue == 1) MONTH_SHORT_YEAR else MONTH_SHORT).format(month)

/** A day under its column: the number on the 1st, 5th, 10th and so on, otherwise nothing. */
fun axisDay(date: LocalDate): String = if (date.dayOfMonth in LABELLED_DAYS) date.dayOfMonth.toString() else ""

/** A day in running text: `Tuesday 3 November`. */
fun dayName(date: LocalDate): String = DAY_NAME.format(date)

/** A month in running text: `November 2026`. */
fun monthName(month: YearMonth): String = MONTH_LONG.format(month)

/** The end of a forecast under its line: `3 Nov`. */
fun shortDate(instant: Instant, zone: ZoneId): String = SHORT_DATE.format(instant.atZone(zone))

/** `YYYY-MM` from Rust as a month. */
fun yearMonth(text: String): YearMonth = YearMonth.parse(text)

/** `YYYY-MM-DD` from Rust as a date. */
fun localDate(text: String): LocalDate = LocalDate.parse(text)
