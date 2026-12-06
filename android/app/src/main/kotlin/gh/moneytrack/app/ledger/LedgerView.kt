package gh.moneytrack.app.ledger

import gh.moneytrack.app.ui.ThreadMark
import gh.moneytrack.app.ui.balanceText
import gh.moneytrack.app.ui.dayMonth
import gh.moneytrack.app.ui.fullName
import gh.moneytrack.app.ui.gutterDate
import gh.moneytrack.app.ui.isNegative
import gh.moneytrack.app.ui.longDate
import gh.moneytrack.app.ui.signedText
import gh.moneytrack.core.Walked
import gh.moneytrack.core.plainText
import java.time.Duration
import java.time.Instant
import java.time.OffsetDateTime
import java.time.ZoneId
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.Direction
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.TransactionDto
import uniffi.mt_ffi.TxSource
import uniffi.mt_ffi.TxStatus

/** How far ahead the ledger lists expected rows. */
val AHEAD: Duration = Duration.ofDays(45)

/**
 * How a settled row got here. Every settled row says, and a row with no mark is one nobody
 * has settled yet — an expected one.
 */
enum class RowMark(val text: String) {
    /** Typed by a person. */
    BY_HAND("By hand"),

    /** Read off a statement by the parser and accepted by a person: that check is the stamp. */
    IMPORTED("Imported"),

    /** Parsed from a message and checked by a person. */
    CHECKED("Checked"),

    /** A correction to a count: a person's act, so it wears the by-hand register. */
    ADJUSTMENT("Adjustment"),

    /** Written by a series, then confirmed by a person when it happened. */
    CONFIRMED("Confirmed"),
    ;

    /**
     * Whether a person checked the row against something the app read for them, so it earns the
     * gold thread and the gold proof word rather than the quiet by-hand register.
     */
    val isStamp: Boolean get() = this == IMPORTED || this == CHECKED
}

/** What runs down [row]'s thread lane: gold if checked, ink if by hand, dots if planned. */
fun threadFor(row: LedgerRow): ThreadMark = when {
    row.isPlanned -> ThreadMark.PLANNED
    row.mark == null -> ThreadMark.NONE
    row.mark.isStamp -> ThreadMark.CHECKED
    else -> ThreadMark.BY_HAND
}

/** One line of the ledger's list, in the order it scrolls. */
sealed interface LedgerLine {
    /** A stable key for the list, unique within one ledger. */
    val key: String

    data object Opening : LedgerLine {
        override val key = "opening"
    }

    /** The head of one day's rows. [section] keeps a day split by the TODAY rule unique. */
    data class DayHead(val day: String, val spokenDay: String, val section: String) : LedgerLine {
        override val key = "day:$section:$day"
    }

    data class Entry(val row: LedgerRow) : LedgerLine {
        override val key = row.id
    }

    data object Today : LedgerLine {
        override val key = "today"
    }

    data class Beyond(val count: Int) : LedgerLine {
        override val key = "beyond"
    }
}

/**
 * Lays [view] out as one list: the starting balance, each past day under its head, the TODAY
 * rule, each planned day under its head, then a count of what lies past the window.
 */
fun ledgerLines(view: LedgerView): List<LedgerLine> = buildList {
    add(LedgerLine.Opening)
    addDays(view.past, "past")
    add(LedgerLine.Today)
    addDays(view.ahead, "ahead")
    if (view.beyond > 0) add(LedgerLine.Beyond(view.beyond))
}

private fun MutableList<LedgerLine>.addDays(rows: List<LedgerRow>, section: String) {
    var day: String? = null
    for (row in rows) {
        if (row.gutter != day) {
            day = row.gutter
            add(LedgerLine.DayHead(row.gutter, row.spokenDate, section))
        }
        add(LedgerLine.Entry(row))
    }
}

/**
 * The rows of [view] that have become checked since [seen] was taken, so the ledger can weave
 * their thread in. With no [seen] (the first look at an account) nothing weaves: a ledger
 * opening is not a check being made.
 */
fun newlyChecked(seen: Set<String>?, view: LedgerView): Set<String> {
    if (seen == null) return emptySet()
    return checkedIds(view) - seen
}

/** The ids of every row in [view] that wears the gold thread. */
fun checkedIds(view: LedgerView): Set<String> =
    (view.past + view.ahead).filter { threadFor(it) == ThreadMark.CHECKED }.mapTo(HashSet()) { it.id }

/** One row as the ledger shows it. Every figure is already text: the screen arranges it. */
data class LedgerRow(
    val id: String,
    val gutter: String,
    /** The day spelled out, for a screen reader. */
    val spokenDate: String,
    val label: String,
    val counterparty: String?,
    /** The category it is filed under, as a chip names it; null when it is filed nowhere. */
    val category: String?,
    val categoryId: String?,
    /** Which way it went, so refiling offers the categories of the matching kind. */
    val direction: Direction,
    val amount: String,
    val isIncome: Boolean,
    val balanceAfter: String,
    /** The balance after this row is below zero. */
    val isShort: Boolean,
    /** Still expected: set in future ink and marked "planned". */
    val isPlanned: Boolean,
    val mark: RowMark?,
    /** Written by a repeating series. */
    val isRepeating: Boolean = false,
    /** Planned, and its date has come: it can be marked as paid or received. */
    val isDue: Boolean = false,
    /**
     * The move between accounts this row is one side of, or null. A move is settled and
     * deleted as a pair, and is never filed under a category.
     */
    val transferId: String? = null,
    /** A balance correction from a count: undone, never edited, since the count sets its amount. */
    val isCorrection: Boolean = false,
) {
    /** What the button on a due row says. */
    val settleLabel: String
        get() = when {
            transferId != null -> "Mark as moved"
            isIncome -> "Mark as received"
            else -> "Mark as paid"
        }
}

/** One account's ledger, read through the reader's today. */
data class LedgerView(
    val accountName: String,
    val currency: String,
    /** What the account holds now, counting only what has happened. */
    val balance: String,
    /** The same balance as Rust rendered it, ungrouped — what a count is typed against. */
    val balancePlain: String,
    val opening: String,
    /** The day the figures are read on, `10 November`. */
    val asOf: String,
    /** Booked now or earlier, oldest first. A pending row in the past stays where it fell. */
    val past: List<LedgerRow>,
    /** Booked after now and within [AHEAD]. */
    val ahead: List<LedgerRow>,
    /** Expected rows past the [AHEAD] window, counted rather than listed. */
    val beyond: Int,
) {
    val isEmpty: Boolean get() = past.isEmpty() && ahead.isEmpty() && beyond == 0
}

/**
 * Arranges an account's walked rows around [now].
 *
 * The balance beside each row is the one `mt-core` walked; nothing here sums anything.
 * Which side of the TODAY rule a row falls on is a matter of when it is booked, read against
 * the reader's clock: a row booked exactly at [now] is past, and one exactly at the end of
 * [AHEAD] is still ahead.
 *
 * Two different balances appear, on purpose. The headline is
 * [confirmedBalance]: what the account holds, counting only what has happened. The figure
 * beside each row is the projected walk, which counts planned rows too — that is what lets
 * one list run on into the outlook. So a planned row dated in the past and still not
 * settled makes the last past row's figure differ from the headline by its amount.
 *
 * @throws IllegalStateException if the walk does not cover the rows it came with — a walk
 *   and a read of the rows that disagree is a bug, and showing it would print wrong numbers.
 */
fun ledgerView(
    account: AccountDto,
    walked: Walked,
    confirmedBalance: MoneyDto,
    categories: List<CategoryDto>,
    now: Instant,
    zone: ZoneId,
): LedgerView {
    val after = walked.walk.entries.associate { it.transactionId to it.balanceAfter }
    val byId = categories.associateBy { it.id }
    val horizon = now.plus(AHEAD)

    val past = mutableListOf<LedgerRow>()
    val ahead = mutableListOf<LedgerRow>()
    var beyond = 0
    for (row in walked.rows) {
        val bookedAt = OffsetDateTime.parse(row.bookedAt).toInstant()
        val balance = checkNotNull(after[row.id]) {
            "the walk of account ${account.id} has no entry for transaction ${row.id}"
        }
        when {
            !bookedAt.isAfter(now) -> past += row.toLedgerRow(bookedAt, balance, byId, zone).let { it.copy(isDue = it.isPlanned) }
            !bookedAt.isAfter(horizon) -> ahead += row.toLedgerRow(bookedAt, balance, byId, zone)
            else -> beyond += 1
        }
    }

    return LedgerView(
        accountName = account.name,
        currency = account.currency,
        balance = balanceText(confirmedBalance),
        balancePlain = confirmedBalance.plainText(),
        opening = balanceText(account.openingBalance),
        asOf = dayMonth(now, zone),
        past = past,
        ahead = ahead,
        beyond = beyond,
    )
}

private fun TransactionDto.toLedgerRow(
    bookedAt: Instant,
    balance: MoneyDto,
    categories: Map<String, CategoryDto>,
    zone: ZoneId,
): LedgerRow {
    val isPlanned = status == TxStatus.PENDING
    return LedgerRow(
        id = id,
        gutter = gutterDate(bookedAt, zone),
        spokenDate = longDate(bookedAt, zone),
        label = label,
        counterparty = counterparty?.takeIf { it.isNotBlank() },
        // A row pointing at a category that has since been deleted reads as filed nowhere,
        // which is what the store's `ON DELETE SET NULL` will make it once it is purged.
        category = categoryId?.let(categories::get)?.let { fullName(it, categories) },
        categoryId = categoryId?.takeIf(categories::containsKey),
        direction = direction,
        amount = signedText(amount, direction),
        isIncome = direction == Direction.IN,
        balanceAfter = balanceText(balance),
        isShort = isNegative(balance),
        isPlanned = isPlanned,
        mark = if (isPlanned) null else markFor(source),
        isRepeating = recurringId != null,
        transferId = transferId,
        isCorrection = source == TxSource.ADJUSTMENT || counted != null,
    )
}

/** What tapping a ledger row opens. Each kind of row is changed its own way. */
sealed interface RowOpening {
    /** An ordinary row: the entry screen, filled in, to change or delete. */
    data object Edit : RowOpening

    /** One side of a move between the person's own accounts: settled or deleted as a pair. */
    data class Move(val transferId: String) : RowOpening

    /** A balance correction: its amount follows from the count, so it is undone, not edited. */
    data object Correction : RowOpening
}

/** How a tap on [row] is answered. */
fun opening(row: LedgerRow): RowOpening = when {
    row.transferId != null -> RowOpening.Move(row.transferId)
    row.isCorrection -> RowOpening.Correction
    else -> RowOpening.Edit
}

private fun markFor(source: TxSource): RowMark = when (source) {
    TxSource.MANUAL -> RowMark.BY_HAND
    TxSource.CSV, TxSource.OFX -> RowMark.IMPORTED
    TxSource.SMS, TxSource.RECEIPT -> RowMark.CHECKED
    TxSource.ADJUSTMENT -> RowMark.ADJUSTMENT
    TxSource.RECURRING -> RowMark.CONFIRMED
}
