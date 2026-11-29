package gh.moneytrack.core

import java.time.Duration
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import uniffi.mt_ffi.ZoneDto
import uniffi.mt_ffi.ZoneTransitionDto

/**
 * How far either side of the dates asked about a table claims to be complete.
 *
 * Rust asks about instants up to 26 hours from a date's UTC midnight; two days is that with
 * room to spare, and claiming more than is needed costs nothing when the table comes from
 * the phone's own zone database.
 */
private val MARGIN: Duration = Duration.ofDays(2)

private val WIRE: DateTimeFormatter = DateTimeFormatter.ISO_INSTANT

/**
 * The reader's zone as the table Rust reads local dates from, complete from [firstDay] to
 * [lastDay].
 *
 * Rust ships no zone database; the phone already has one. A zone that never shifts —
 * Ghana's — crosses as its one offset. Any other crosses as the offset in force at the start
 * of the window, every change within it, and the window it claims, so a question about a
 * date outside it is refused in Rust rather than answered wrongly.
 */
fun zoneTable(zone: ZoneId, firstDay: LocalDate, lastDay: LocalDate): ZoneDto {
    require(!lastDay.isBefore(firstDay)) { "the window ends ($lastDay) before it starts ($firstDay)" }
    val rules = zone.rules
    val from: Instant = firstDay.atStartOfDay(ZoneOffset.UTC).toInstant().minus(MARGIN)
    val through: Instant = lastDay.plusDays(1).atStartOfDay(ZoneOffset.UTC).toInstant().plus(MARGIN)
    val base = rules.getOffset(from).totalSeconds
    if (rules.isFixedOffset) return ZoneDto(base, emptyList(), null, null)

    val transitions = mutableListOf<ZoneTransitionDto>()
    var next = rules.nextTransition(from)
    while (next != null && !next.instant.isAfter(through)) {
        transitions += ZoneTransitionDto(at = WIRE.format(next.instant), offsetSeconds = next.offsetAfter.totalSeconds)
        next = rules.nextTransition(next.instant)
    }
    return ZoneDto(
        baseOffsetSeconds = base,
        transitions = transitions,
        coversFrom = WIRE.format(from),
        coversThrough = WIRE.format(through),
    )
}
