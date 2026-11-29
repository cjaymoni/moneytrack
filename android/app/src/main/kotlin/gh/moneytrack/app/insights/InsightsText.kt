package gh.moneytrack.app.insights

import gh.moneytrack.app.ui.balanceText
import gh.moneytrack.app.ui.dayName
import gh.moneytrack.app.ui.gutterDate
import gh.moneytrack.app.ui.localDate
import gh.moneytrack.app.ui.longDate
import gh.moneytrack.app.ui.monthName
import gh.moneytrack.app.ui.yearMonth
import java.time.Instant
import java.time.ZoneId
import uniffi.mt_ffi.DailyDto
import uniffi.mt_ffi.DayDto
import uniffi.mt_ffi.OutlookDto
import uniffi.mt_ffi.Shortfall
import uniffi.mt_ffi.TrendDto
import uniffi.mt_ffi.TrendMonthDto

// What the insights screens say, as plain functions of Rust's figures, so the words can be
// tested without a screen. The wording follows the web's, word for word where the phone
// offers the same thing.

/** Whether nothing came in or went out in any month of a trend. */
fun isQuiet(trend: TrendDto): Boolean =
    trend.months.all { it.income.minorUnits == 0L && it.spending.minorUnits == 0L }

/** The picked month's figures under the chart, standing in for the web's hover card. */
fun monthFigures(month: TrendMonthDto, currency: String): String =
    "${monthName(yearMonth(month.month))}: ${balanceText(month.income)} $currency in, " +
        "${balanceText(month.spending)} $currency out, ${balanceText(month.net)} $currency difference."

/** What a screen reader says for a month's column. */
fun monthSpoken(month: TrendMonthDto, currency: String): String =
    "${monthName(yearMonth(month.month))}: money in ${balanceText(month.income)} $currency, " +
        "money out ${balanceText(month.spending)} $currency"

/**
 * The day the most left on, the first of equals. Compared by amount, not by bar height:
 * heights are rounded to the scale and are for drawing only.
 */
fun biggestDay(daily: DailyDto): DayDto? =
    daily.days.filter { it.spending.minorUnits > 0 }.maxByOrNull { it.spending.minorUnits }

/**
 * A month's spending in a sentence, or null when nothing was spent: "120.00 GHS in all, on
 * 4 days. The most was 50.00 on Tuesday 3 November."
 */
fun dailySummary(daily: DailyDto): String? {
    val biggest = biggestDay(daily) ?: return null
    val spendingDays = daily.days.count { it.spending.minorUnits > 0 }
    val dayWord = if (spendingDays == 1) "day" else "days"
    return "${balanceText(daily.total)} ${daily.currency} in all, on $spendingDays $dayWord. " +
        "The most was ${balanceText(biggest.spending)} on ${dayName(localDate(biggest.date))}."
}

/** What a forecast concludes about one account, and whether it is a warning. */
data class Verdict(val text: String, val isWarning: Boolean)

/** The sentence at the top of an account's forecast. */
fun verdict(outlook: OutlookDto, days: Int, zone: ZoneId): Verdict {
    val currency = outlook.account.currency
    return when (outlook.shortfall) {
        Shortfall.ALREADY -> Verdict(
            "Below zero now: ${balanceText(outlook.start)} $currency. " +
                "A planned payment with a past date is still counted as planned.",
            isWarning = true,
        )
        Shortfall.AT -> {
            val point = outlook.points.firstOrNull { it.transaction.id == outlook.shortfallTransactionId }
                ?: return Verdict("Goes below zero in the next $days days.", isWarning = true)
            val on = longDate(Instant.parse(point.transaction.bookedAt), zone)
            Verdict(
                "Goes below zero on $on: ${point.transaction.label} takes it to " +
                    "${balanceText(point.balanceAfter)} $currency.",
                isWarning = true,
            )
        }
        Shortfall.NONE -> Verdict("Stays above zero for the next $days days.", isWarning = false)
    }
}

/** The label over the low point: coming up, or today. */
fun lowPointLabel(outlook: OutlookDto): String =
    if (outlook.lowTransactionId == null) "Lowest point is today" else "Lowest point coming up"

/** The line under the low point: when and why, and where the balance stands now. */
fun lowPointDetail(outlook: OutlookDto, zone: ZoneId): String {
    val now = balanceText(outlook.start)
    val low = outlook.points.firstOrNull { it.transaction.id == outlook.lowTransactionId }
        ?: return "Balance now $now"
    val on = gutterDate(Instant.parse(low.transaction.bookedAt), zone)
    return "On $on, after ${low.transaction.label} · balance now $now"
}

/** An account's line on the trends screen: where it stands and how low it goes. */
fun balanceAheadLine(outlook: OutlookDto, zone: ZoneId): String {
    val currency = outlook.account.currency
    val low = outlook.points.firstOrNull { it.transaction.id == outlook.lowTransactionId }
    val whenLow = low?.let { " on ${gutterDate(Instant.parse(it.transaction.bookedAt), zone)}" } ?: " today"
    return "now ${balanceText(outlook.start)} $currency, lowest ${balanceText(outlook.low)} $currency$whenLow"
}
