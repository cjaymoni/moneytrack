package gh.moneytrack.app.ui

import gh.moneytrack.core.plainText
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.BridgeException
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.MoneyDto

// Presentation, and only presentation — the Kotlin twin of `web/src/ui/format.ts`.
//
// Nothing here adds, scales or rounds an amount: `mt-core` decides where the decimal point
// goes and writes the figure, and this file only decides where the thousands commas go and
// which sign a direction prints. The two clients have to agree on every string below.

/** The real minus sign, so a negative figure lines up with the tabular digits beside it. */
const val MINUS = "−"

private val RENDERED = Regex("""^(-?)(\d+)(\.\d+)?$""")
private val THOUSANDS = Regex("""\B(?=(\d{3})+(?!\d))""")

/**
 * Groups the whole part of a rendered amount in threes: `"-12500.00"` → `"−12,500.00"`.
 *
 * Text in, text out. A string that is not the shape `mt-core` writes is returned as it came
 * rather than guessed at.
 */
fun grouped(rendered: String): String {
    val match = RENDERED.matchEntire(rendered) ?: return rendered
    val (sign, whole, fraction) = match.destructured
    return (if (sign.isEmpty()) "" else MINUS) + whole.replace(THOUSANDS, ",") + fraction
}

/** A balance, grouped, carrying its own sign. */
fun balanceText(money: MoneyDto): String = grouped(money.plainText())

/**
 * A row's amount with the sign its direction gives it: money in is `+`, money out is `−`.
 *
 * The stored amount is always positive and the direction says which way it went, so this
 * picks a prefix from a word — it never negates.
 */
fun signedText(amount: MoneyDto, direction: Direction): String {
    val prefix = when (direction) {
        Direction.IN -> "+"
        Direction.OUT -> MINUS
    }
    return prefix + grouped(amount.plainText())
}

/** Whether a balance is below zero: a sign read off the figure, not a sum. */
fun isNegative(money: MoneyDto): Boolean = money.minorUnits < 0

private val GUTTER = DateTimeFormatter.ofPattern("dd MMM", Locale.UK)
private val LONG = DateTimeFormatter.ofPattern("EEEE d MMMM yyyy", Locale.UK)
private val DAY_MONTH = DateTimeFormatter.ofPattern("d MMMM", Locale.UK)

/** The date gutter, `10 NOV`, on the reader's own clock. */
fun gutterDate(instant: Instant, zone: ZoneId): String =
    GUTTER.format(instant.atZone(zone)).uppercase(Locale.UK)

/** The same day spelled out, for a screen reader. */
fun longDate(instant: Instant, zone: ZoneId): String = LONG.format(instant.atZone(zone))

/** A day in running text: `10 November`. */
fun dayMonth(instant: Instant, zone: ZoneId): String = DAY_MONTH.format(instant.atZone(zone))

/** What each kind of account is called on screen; the web's `KIND_NAMES`. */
fun kindName(kind: AccountKind): String = when (kind) {
    AccountKind.CASH -> "Cash"
    AccountKind.MOMO -> "Mobile money"
    AccountKind.BANK -> "Bank"
    AccountKind.CARD -> "Card"
}

/**
 * Says what to fix about an amount Rust would not read, in words a person can act on.
 *
 * `mt-core`'s reasons are written for a developer ("no digits"). The mapping is on its
 * wording, which is fragile by nature, so the app's tests run these cases against the real
 * library: a reworded reason fails a test rather than silently showing the fallback.
 */
fun amountProblem(refusal: BridgeException, currency: String): String = when (refusal) {
    is BridgeException.InvalidAmount -> when {
        refusal.reason.contains("decimal places") -> "That has more decimal places than $currency uses."
        refusal.reason.contains("larger than") || refusal.reason.contains("out of range") ->
            "That is larger than any one entry can be."
        else -> "Enter the amount as digits, like 12.50 — no commas."
    }
    is BridgeException.InvalidCurrency -> "$currency is not a currency this app knows."
    else -> "That amount could not be read."
}
