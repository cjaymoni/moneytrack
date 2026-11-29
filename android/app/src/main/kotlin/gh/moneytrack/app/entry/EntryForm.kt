package gh.moneytrack.app.entry

import gh.moneytrack.app.ui.amountProblem
import gh.moneytrack.core.parseMoney
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import uniffi.mt_ffi.BridgeException
import uniffi.mt_ffi.CategorisationDto
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.TxStatus
import uniffi.mt_ffi.VerdictBasis

/** A field on the entry form that can be refused. */
enum class EntryField { AMOUNT, LABEL }

/** What the person has typed so far. */
data class EntryFields(
    val direction: Direction = Direction.OUT,
    val amount: String = "",
    val label: String = "",
    val counterparty: String = "",
    /** The category it is filed under, or null for none. */
    val categoryId: String? = null,
    /**
     * The person pressed a chip, so [categoryId] is theirs. Until they do, a suggestion may
     * fill it and change it as they type; after, a suggestion is only ever shown.
     */
    val isCategoryByHand: Boolean = false,
    /** The day it happened, or is expected to, on the reader's calendar. */
    val date: LocalDate,
    /**
     * The person picked [date]. Until they do it means "today", whichever day that is when
     * the entry is saved — not the day the form happened to open.
     */
    val isDateByHand: Boolean = false,
    /** Still to happen: written as pending, so the forecast counts it and the balance does not. */
    val isExpected: Boolean = false,
) {
    /**
     * Moves the entry to [day]. A day still to come makes the row expected; a day already
     * here makes it settled. The switch stays the person's to change afterwards.
     */
    fun dated(day: LocalDate, today: LocalDate): EntryFields =
        copy(date = day, isDateByHand = true, isExpected = day.isAfter(today))

    /**
     * The form as of [today]. A date the person never touched follows the calendar, so a
     * form opened before midnight and saved after is booked now, not at midday yesterday;
     * a picked date stays exactly as picked.
     */
    fun asOf(today: LocalDate): EntryFields = if (isDateByHand) this else copy(date = today)

    /**
     * Turns the entry the other way. A spending category does not carry over to money in,
     * or the other way, so a change of direction clears it.
     */
    fun directed(direction: Direction): EntryFields =
        if (direction == this.direction) {
            this
        } else {
            copy(direction = direction, categoryId = null, isCategoryByHand = false)
        }

    /** The person pressed a chip: [categoryId] is theirs from now on, even if it is none. */
    fun filedByHand(categoryId: String?): EntryFields = copy(categoryId = categoryId, isCategoryByHand = true)

    /**
     * Lets a suggestion fill the category, unless the person has already chosen one. A
     * suggestion of nothing clears a category only a suggestion put there.
     */
    fun suggested(suggestion: CategorySuggestion?): EntryFields =
        if (isCategoryByHand) this else copy(categoryId = suggestion?.categoryId)

    /** What a suggestion is asked about: nothing, until there are words to go on. */
    val suggestionQuery: SuggestionQuery?
        get() {
            val words = label.trim()
            val who = counterparty.trim().ifEmpty { null }
            return if (words.isEmpty() && who == null) null else SuggestionQuery(words, who, direction)
        }
}

/** The words a suggestion is read from, and which way the money went. */
data class SuggestionQuery(val label: String, val counterparty: String?, val direction: Direction)

/** A category the ladder proposed, and the line that says why. */
data class CategorySuggestion(val categoryId: String, val reason: String)

/**
 * Turns the ladder's verdict into a suggestion a person can read, or null when there is
 * nothing to propose. A verdict naming a category this screen does not have — deleted since
 * the list was read — proposes nothing rather than a chip that is not there.
 */
fun suggestionFrom(verdict: CategorisationDto, categories: Map<String, CategoryDto>): CategorySuggestion? {
    val category = verdict.categoryId?.let(categories::get) ?: return null
    val why = when (verdict.basis) {
        VerdictBasis.HISTORY -> "as you filed it last time."
        VerdictBasis.RULE -> "from a rule you set."
        // Neither reaches a row being typed: nothing states a category outright, and an
        // unmatched verdict has no category to get this far with.
        VerdictBasis.EXPLICIT, VerdictBasis.UNMATCHED -> return null
    }
    return CategorySuggestion(category.id, "${category.name}, $why")
}

/**
 * What to say about stored rules that would not compile, or null when every rule did. Said
 * on the screen because a rule that silently stops firing changes how rows are filed.
 */
fun skippedRulesNotice(verdict: CategorisationDto): String? = when (val count = verdict.skippedRules.size) {
    0 -> null
    1 -> "One saved rule could not be read, so suggestions skip it."
    else -> "$count saved rules could not be read, so suggestions skip them."
}

/** A checked entry, ready to write. */
data class CheckedEntry(
    val direction: Direction,
    val minorUnits: Long,
    val label: String,
    val counterparty: String?,
    val categoryId: String?,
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
 *
 * The fast path is amount, category, done: with a category chosen and no words of its own,
 * the row is labelled with the category's name, [categoryName]. Making someone type
 * "Transport" under the Transport chip they just pressed is the slow path the plan warns
 * about. The web labels such a row the same way.
 */
fun checkEntry(
    fields: EntryFields,
    currency: String,
    categoryName: String?,
    now: Instant,
    zone: ZoneId,
): EntryCheck {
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

    val label = fields.label.trim().ifEmpty { categoryName.orEmpty() }
    if (label.isEmpty()) {
        problems[EntryField.LABEL] = "Say what it was, like “Trotro”, or pick a category."
    }

    if (problems.isNotEmpty() || minorUnits == null) return EntryCheck.Refused(problems)

    return EntryCheck.Ready(
        CheckedEntry(
            direction = fields.direction,
            minorUnits = minorUnits,
            label = label,
            counterparty = fields.counterparty.trim().ifEmpty { null },
            categoryId = fields.categoryId,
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
