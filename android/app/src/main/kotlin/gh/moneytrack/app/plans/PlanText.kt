package gh.moneytrack.app.plans

import gh.moneytrack.app.ui.MINUS
import gh.moneytrack.app.ui.balanceText
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.util.Locale
import uniffi.mt_ffi.BudgetLevel
import uniffi.mt_ffi.BudgetPeriod
import uniffi.mt_ffi.BudgetStatusDto
import uniffi.mt_ffi.BudgetViewDto
import uniffi.mt_ffi.RecurrenceFreq

// What the budgets and repeating screens say, as plain functions of Rust's figures. The
// wording follows the web's, except where the web's reads badly and the phone says it
// better; those places say so.

/** Basis points in a whole, and in each tenth of the meter. */
private const val WHOLE_BPS = 10_000
private const val TENTH_BPS = 1_000

/** The meter's cells either side of the limit. */
const val METER_TENTHS = 10

/** What Rust reports for spending so far past the limit that the count stopped. */
private const val FAR_PAST_BPS = 65_535

private val DAY_MONTH = DateTimeFormatter.ofPattern("d MMMM", Locale.UK)

/** How often a budget renews, after its limit: "500.00 GHS a month". */
fun periodWord(period: BudgetPeriod): String = when (period) {
    BudgetPeriod.WEEKLY -> "a week"
    BudgetPeriod.MONTHLY -> "a month"
    BudgetPeriod.YEARLY -> "a year"
}

/** How much of the limit is used: "85%", or "far past" once Rust stopped counting. */
fun usedLabel(usedBps: Int): String = if (usedBps >= FAR_PAST_BPS) "far past" else "${usedBps / 100}%"

/**
 * The meter, as whole tenths: filled up to the limit, then past it, with a half cell for
 * a part-tenth past it. Partial tenths before the limit are not drawn, as on the web: a
 * cell is either spent or not.
 */
data class Meter(val filled: Int, val past: Int, val hasHalf: Boolean)

fun meter(usedBps: Int): Meter {
    val filled = minOf(usedBps / TENTH_BPS, METER_TENTHS)
    val beyond = maxOf(usedBps - WHOLE_BPS, 0)
    val past = minOf(beyond / TENTH_BPS, METER_TENTHS)
    return Meter(filled = filled, past = past, hasHalf = past < METER_TENTHS && beyond % TENTH_BPS > 0)
}

/** The line under a budget's meter, left and right, and whether it is over. */
data class BudgetFoot(val left: String, val right: String, val isOver: Boolean)

/**
 * Where a budget stands, in words. Two lines read better than the web's: the last day of a
 * period says "last day today" rather than "today is the last day to go", and spending
 * exactly the limit says "Limit reached" rather than "0.00 left".
 */
fun budgetFoot(now: BudgetStatusDto, today: LocalDate): BudgetFoot {
    val isOver = now.level == BudgetLevel.OVER
    val daysLeft = ChronoUnit.DAYS.between(today, LocalDate.parse(now.periodEndsOn)) + 1
    val left = when {
        // The amount over is the remaining figure Rust formatted, read without its sign.
        isOver && now.remaining.minorUnits < 0 -> "Over by ${balanceText(now.remaining).removePrefix(MINUS)}"
        isOver -> "Limit reached"
        daysLeft <= 1 -> "${balanceText(now.remaining)} left, last day today"
        else -> "${balanceText(now.remaining)} left, $daysLeft days to go"
    }
    val warning = if (now.level == BudgetLevel.WARNING) " · close to the limit" else ""
    return BudgetFoot(left = left, right = "${usedLabel(now.usedBps.toInt())} of the limit used$warning", isOver = isOver)
}

/**
 * Where this period's planned payments take a budget, or null when they change nothing:
 * "Planned payments this period take it to 1,050.00 (105%) — over the limit."
 */
fun plannedLine(view: BudgetViewDto): String? {
    val now = view.now ?: return null
    val expected = view.expected ?: return null
    if (expected.spent.minorUnits == now.spent.minorUnits) return null
    val crossing = when {
        expected.level == now.level -> ""
        expected.level == BudgetLevel.OVER -> " — over the limit"
        expected.level == BudgetLevel.WARNING -> " — close to the limit"
        else -> ""
    }
    return "Planned payments this period take it to ${balanceText(expected.spent)} " +
        "(${usedLabel(expected.usedBps.toInt())})$crossing."
}

/** An ended or not-yet-started budget in one line: "Food: 500.00 GHS a month, until …". */
fun earlierLine(view: BudgetViewDto, longDate: (LocalDate) -> String): String {
    val budget = view.budget
    val until = budget.endsOn?.let { ", until ${longDate(LocalDate.parse(it))}" }.orEmpty()
    return "${view.name}: ${balanceText(budget.cap)} ${budget.cap.currency} ${periodWord(budget.period)}$until"
}

/** "1st", "2nd", "3rd", "4th" … "11th", "12th", "13th" … "21st". */
fun ordinal(day: Int): String {
    val suffix = when {
        day % 100 in 11..13 -> "th"
        day % 10 == 1 -> "st"
        day % 10 == 2 -> "nd"
        day % 10 == 3 -> "rd"
        else -> "th"
    }
    return "$day$suffix"
}

/** How a series repeats, in words: "Every month on the 1st", "Every 2 weeks on Friday". */
fun cadence(freq: RecurrenceFreq, interval: Int, startsOn: LocalDate): String {
    fun every(one: String, many: String) = if (interval == 1) "Every $one" else "Every $interval $many"
    return when (freq) {
        RecurrenceFreq.DAILY -> every("day", "days")
        RecurrenceFreq.WEEKLY -> "${every("week", "weeks")} on ${weekday(startsOn.dayOfWeek)}"
        RecurrenceFreq.MONTHLY -> {
            val shorter = if (startsOn.dayOfMonth > 28) ", or the last day of a shorter month" else ""
            "${every("month", "months")} on the ${ordinal(startsOn.dayOfMonth)}$shorter"
        }
        RecurrenceFreq.YEARLY -> "${every("year", "years")} on ${DAY_MONTH.format(startsOn)}"
    }
}

private fun weekday(day: DayOfWeek): String = day.getDisplayName(TextStyle.FULL, Locale.UK)

/**
 * The add form's summary as it is filled in: "Every month on the 1st, from Tuesday 1
 * December 2026." A first date already gone says what will happen to the dates before today.
 */
fun seriesSummary(
    freq: RecurrenceFreq,
    interval: Int,
    startsOn: LocalDate,
    endsOn: LocalDate?,
    today: LocalDate,
    longDate: (LocalDate) -> String,
): String {
    val until = endsOn?.let { " until ${longDate(it)}" }.orEmpty()
    val past = if (startsOn.isBefore(today)) " Dates already past are added as planned, for you to mark as paid." else ""
    return "${cadence(freq, interval, startsOn)}, from ${longDate(startsOn)}$until.$past"
}
