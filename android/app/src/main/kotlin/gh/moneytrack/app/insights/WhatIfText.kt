package gh.moneytrack.app.insights

import gh.moneytrack.app.ui.balanceText
import java.time.Instant
import java.time.YearMonth
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.WhatIfDto
import uniffi.mt_ffi.WhatIfKind
import uniffi.mt_ffi.WhatIfSuggestionDto

// What the forecast's what-if switches say, as plain functions of Rust's suggestions. The
// wording is the iPhone's, so the two apps list the same switches in the same words.

/** One what-if switch: what it says, and what to hand back to the outlook when it is on. */
data class WhatIfLine(
    /** Stable across reads for the same suggestion, so a switch keeps its state. */
    val id: String,
    /** "Pay rent on 29 Nov". */
    val title: String,
    /** "After salary instead of the 25th". */
    val sub: String,
    val whatIf: WhatIfDto,
)

private val SHORT = DateTimeFormatter.ofPattern("d MMM", Locale.UK)
private val MONTH = DateTimeFormatter.ofPattern("MMMM", Locale.UK)

/**
 * The suggestions as switch rows, in the order they came. A suggestion missing what its kind
 * needs is left out rather than worded from nothing.
 *
 * @param categories to name the category a spend-less amount is the daily cost of.
 * @param now the moment the forecast starts, to say "this month" when a pause falls in it.
 */
fun whatIfLines(
    suggestions: List<WhatIfSuggestionDto>,
    categories: List<CategoryDto>,
    now: Instant,
    zone: ZoneId,
): List<WhatIfLine> = suggestions.mapNotNull { suggestion ->
    when (suggestion.kind) {
        WhatIfKind.PAY_AFTER -> {
            val row = suggestion.transaction ?: return@mapNotNull null
            val income = suggestion.income ?: return@mapNotNull null
            val shift = suggestion.whatIf as? WhatIfDto.Shift ?: return@mapNotNull null
            val usual = Instant.parse(row.bookedAt).atZone(zone)
            WhatIfLine(
                id = "pay-after:${row.id}",
                title = "Pay ${runningText(row.label)} on ${SHORT.format(Instant.parse(shift.to).atZone(zone))}",
                sub = "After ${runningText(income.label)} instead of the ${ordinal(usual.dayOfMonth)}",
                whatIf = suggestion.whatIf,
            )
        }
        WhatIfKind.SKIP -> {
            val row = suggestion.transaction ?: return@mapNotNull null
            val on = Instant.parse(row.bookedAt).atZone(zone)
            val isThisMonth = YearMonth.from(on) == YearMonth.from(now.atZone(zone))
            val whenText = if (isThisMonth) "this month" else "in ${MONTH.format(on)}"
            WhatIfLine(
                id = "skip:${row.id}",
                title = "Pause ${row.label} $whenText",
                sub = "Saves ${balanceText(row.amount)} on ${SHORT.format(on)}",
                whatIf = suggestion.whatIf,
            )
        }
        WhatIfKind.SPEND_LESS -> {
            val less = suggestion.whatIf as? WhatIfDto.SpendLess ?: return@mapNotNull null
            val category = categories.firstOrNull { it.id == suggestion.categoryId }
            WhatIfLine(
                id = "spend-less:${less.accountId}:${suggestion.categoryId.orEmpty()}",
                title = "Spend ${wholeUnits(balanceText(less.perDay))} less a day",
                sub = category?.let { "About what ${runningText(it.name)} costs you" } ?: "Every day in this range",
                whatIf = suggestion.whatIf,
            )
        }
    }
}

/**
 * A label as it reads mid-sentence: "Rent" becomes "rent", but "DStv" and "GCB salary" keep
 * their capitals, since a second capital marks a name or an acronym, not a sentence start.
 */
fun runningText(label: String): String {
    val first = label.firstOrNull() ?: return label
    if (!first.isUpperCase()) return label
    if (label.length > 1 && label[1].isUpperCase()) return label
    return first.lowercase() + label.substring(1)
}

/** A day of the month as an English ordinal: 1st, 2nd, 3rd, 11th, 22nd. */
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

/** "20.00" as "20": the core rounds a spend-less amount down to whole units already. */
private fun wholeUnits(rendered: String): String {
    val point = rendered.indexOf('.')
    if (point < 0) return rendered
    return if (rendered.substring(point + 1).all { it == '0' }) rendered.substring(0, point) else rendered
}
