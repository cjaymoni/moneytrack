package gh.moneytrack.app.entry

import gh.moneytrack.app.ui.amountProblem
import gh.moneytrack.core.parseMoney
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import uniffi.mt_ffi.BridgeException
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.TxStatus

/** A field on the entry form that can be refused. */
enum class EntryField { AMOUNT, LABEL }

/** What the person has typed so far. */
data class EntryFields(
    val direction: Direction = Direction.OUT,
    val amount: String = "",
    val label: String = "",
    val counterparty: String = "",
    /** The day it happened, or is expected to, on the reader's calendar. */
    val date: LocalDate,
    /** Still to happen: written as pending, so the forecast counts it and the balance does not. */
    val isExpected: Boolean = false,
) {
    /**
     * Moves the entry to [day]. A day still to come makes the row expected; a day already
     * here makes it settled. The switch stays the person's to change afterwards.
     */
    fun dated(day: LocalDate, today: LocalDate): EntryFields =
        copy(date = day, isExpected = day.isAfter(today))
}

/** A checked entry, ready to write. */
data class CheckedEntry(
    val direction: Direction,
    val minorUnits: Long,
    val label: String,
    val counterparty: String?,
    val bookedAt: Instant,
    val status: TxStatus,
)

/** The verdict on a form: ready to write, or what to fix, field by field. */
sealed interface EntryCheck {
    data class Ready(val entry: CheckedEntry) : EntryCheck
    data class Refused(val problems: Map<EntryField, String>) : EntryCheck
}

/**
 * Checks the form against [currency], reading the amount in Rust.
 *
 * The amount must be above zero because the direction carries the sign: a negative figure
 * under "Out" would be money in that looks like money out.
 */
fun checkEntry(fields: EntryFields, currency: String, now: Instant, zone: ZoneId): EntryCheck {
    val problems = mutableMapOf<EntryField, String>()

    val typed = fields.amount.trim()
    val minorUnits: Long? = if (typed.isEmpty()) {
        problems[EntryField.AMOUNT] = "Enter an amount."
        null
    } else {
        try {
            parseMoney(typed, currency).minorUnits
        } catch (refusal: BridgeException) {
            problems[EntryField.AMOUNT] = amountProblem(refusal, currency)
            null
        }
    }
    if (minorUnits != null && minorUnits <= 0) {
        problems[EntryField.AMOUNT] = "Enter an amount above zero. Out or In says which way it went."
    }

    val label = fields.label.trim()
    if (label.isEmpty()) problems[EntryField.LABEL] = "Say what it was, like “Trotro” or “Rent”."

    if (problems.isNotEmpty() || minorUnits == null) return EntryCheck.Refused(problems)

    return EntryCheck.Ready(
        CheckedEntry(
            direction = fields.direction,
            minorUnits = minorUnits,
            label = label,
            counterparty = fields.counterparty.trim().ifEmpty { null },
            bookedAt = bookedAt(fields.date, now, zone),
            status = if (fields.isExpected) TxStatus.PENDING else TxStatus.CONFIRMED,
        )
    )
}

/**
 * The instant to book a row at, from the day the person picked.
 *
 * Today means now, so two entries typed today keep the order they were typed in. Any other
 * day is midday there: far enough from midnight that no zone change moves it onto a
 * neighbouring date. The web client books the same way.
 */
fun bookedAt(day: LocalDate, now: Instant, zone: ZoneId): Instant =
    if (day == now.atZone(zone).toLocalDate()) now else day.atTime(LocalTime.NOON).atZone(zone).toInstant()
