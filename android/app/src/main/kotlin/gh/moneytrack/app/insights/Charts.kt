package gh.moneytrack.app.insights

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.CROSS_HATCH_DEGREES
import gh.moneytrack.app.ui.HATCH_DEGREES
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.hatch
import gh.moneytrack.app.ui.axisDay
import gh.moneytrack.app.ui.axisMonth
import gh.moneytrack.app.ui.localDate
import gh.moneytrack.app.ui.shortDate
import gh.moneytrack.app.ui.tickLabel
import gh.moneytrack.app.ui.yearMonth
import java.time.Instant
import java.time.YearMonth
import java.time.ZoneId
import kotlinx.coroutines.flow.first
import uniffi.mt_ffi.DailyDto
import uniffi.mt_ffi.OutlookDto
import uniffi.mt_ffi.TickDto
import uniffi.mt_ffi.TrendDto

// Every height and width drawn here is a level Rust worked out, 0 to 10 000 on a shared
// scale, or a share of a total. These composables turn levels into pixels and measure no
// money themselves; each chart has its numbers beside it as text, so nothing is only a
// colour or a shape.

/** The whole of a scale, in basis points. */
private const val FULL = 10_000f

/** The room on the left for gridline labels. */
private val GUTTER = 56.dp

private val MONTH_PLOT = 200.dp
private val DAY_PLOT = 160.dp
private val LINE_PLOT = 160.dp

/** Room above the highest and below the lowest balance on the line. */
private val LINE_INSET = 10.dp

private val MONTH_BAR = 24.dp
private val DAY_BAR = 14.dp
private val BAR_GAP = 2.dp

/** A share's bar on the breakdowns: thin on the spending screen, chunkier on trends. */
val SHARE_BAR_THIN = 4.dp
val SHARE_BAR_CHILD = 2.dp
val SHARE_BAR_THICK = 12.dp

/** How far a level sits down from the top of a plot [height] pixels tall. */
private fun levelY(levelBps: UShort, height: Float): Float = height * (1f - levelBps.toInt() / FULL)

/** Gridline labels, each centred on its line. */
@Composable
private fun TickLabels(ticks: List<TickDto>, height: Dp) {
    val palette = MoneytrackTheme.palette
    Box(Modifier.width(GUTTER).height(height)) {
        ticks.forEach { tick ->
            val fromTop = height * (1f - tick.levelBps.toInt() / FULL)
            Text(
                tickLabel(tick.amount),
                style = MaterialTheme.typography.labelSmall,
                color = palette.ink3,
                textAlign = TextAlign.End,
                maxLines = 1,
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .offset(y = fromTop - 7.dp)
                    .padding(end = Spacing.C2),
            )
        }
    }
}

/** The gridlines across a plot; the zero line is the strong one. */
private fun DrawScope.gridlines(ticks: List<TickDto>, rule: Color, baseline: Color) {
    ticks.forEachIndexed { index, tick ->
        val y = levelY(tick.levelBps, size.height)
        drawLine(if (index == 0) baseline else rule, Offset(0f, y), Offset(size.width, y), strokeWidth = 1.dp.toPx())
    }
}

/** A bar standing on the bottom of its column, its top corners rounded. */
private fun DrawScope.bar(left: Float, width: Float, levelBps: UShort, color: Color, radius: Float) {
    val top = levelY(levelBps, size.height)
    val height = size.height - top
    if (height <= 0f) return
    drawRoundRect(color, Offset(left, top), Size(width, height + radius), CornerRadius(radius, radius))
}

/**
 * Money in and out, a month to a column, each column a button that picks its month.
 *
 * Every column is at least the 48dp touch floor wide; twelve months on a phone do not fit
 * at that, so the plot scrolls sideways and opens at the latest month.
 */
@Composable
fun MonthBars(trend: TrendDto, picked: YearMonth, onPick: (YearMonth) -> Unit) {
    val palette = MoneytrackTheme.palette
    val months = trend.months
    Row(Modifier.fillMaxWidth()) {
        TickLabels(trend.ticks, MONTH_PLOT)
        BoxWithConstraints(Modifier.weight(1f)) {
            val column = maxOf(Spacing.TARGET, maxWidth / months.size.coerceAtLeast(1))
            val scroll = rememberScrollState()
            // Open at the latest month once the row has been measured: before that the
            // scroll's extent is still zero and there is nowhere to go.
            LaunchedEffect(months.size) {
                val end = snapshotFlow { scroll.maxValue }.first { it > 0 }
                scroll.scrollTo(end)
            }
            Column(Modifier.horizontalScroll(scroll)) {
                Box(Modifier.width(column * months.size).height(MONTH_PLOT)) {
                    Canvas(Modifier.fillMaxWidth().fillMaxHeight()) { gridlines(trend.ticks, palette.rule, palette.ruleStrong) }
                    Row(Modifier.selectableGroup()) {
                        months.forEach { month ->
                            val thisMonth = yearMonth(month.month)
                            val isPicked = thisMonth == picked
                            Box(
                                Modifier
                                    .width(column)
                                    .height(MONTH_PLOT)
                                    .background(if (isPicked) palette.sunk else Color.Transparent)
                                    .selectable(selected = isPicked, role = Role.RadioButton, onClick = { onPick(thisMonth) })
                                    .semantics { contentDescription = monthSpoken(month, trend.currency) },
                            ) {
                                Canvas(Modifier.fillMaxWidth().fillMaxHeight()) {
                                    val gap = BAR_GAP.toPx()
                                    val width = minOf(MONTH_BAR.toPx(), (size.width - gap * 3) / 2)
                                    val left = (size.width - width * 2 - gap) / 2
                                    val radius = 4.dp.toPx()
                                    bar(left, width, month.incomeLevelBps, palette.chartIn, radius)
                                    bar(left + width + gap, width, month.spendingLevelBps, palette.chartOut, radius)
                                }
                            }
                        }
                    }
                }
                Row {
                    months.forEachIndexed { index, month ->
                        val thisMonth = yearMonth(month.month)
                        val isPicked = thisMonth == picked
                        Text(
                            axisMonth(thisMonth, isFirst = index == 0),
                            style = MaterialTheme.typography.labelSmall,
                            fontWeight = if (isPicked) FontWeight.SemiBold else null,
                            color = if (isPicked) palette.ink else palette.ink3,
                            textAlign = TextAlign.Center,
                            maxLines = 2,
                            modifier = Modifier.width(column).padding(top = Spacing.C1).clearAndSetSemantics {},
                        )
                    }
                }
            }
        }
    }
}

/** The key under the month chart: which colour is which. */
@Composable
fun MonthKey() {
    val palette = MoneytrackTheme.palette
    Row(verticalAlignment = Alignment.CenterVertically) {
        KeyItem(palette.chartIn, "Money in")
        Spacer(Modifier.width(Spacing.C4))
        KeyItem(palette.chartOut, "Money out")
    }
}

@Composable
private fun KeyItem(color: Color, text: String) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(12.dp).background(color))
        Spacer(Modifier.width(Spacing.C2))
        Text(text, style = MaterialTheme.typography.labelMedium, color = MoneytrackTheme.palette.ink2)
    }
}

/**
 * One month's spending, a day to a column. Drawn only: the sentence and the table beside it
 * are what a screen reader gets, so the chart itself is silent.
 */
@Composable
fun DayBars(daily: DailyDto) {
    val palette = MoneytrackTheme.palette
    val days = daily.days
    Column(Modifier.fillMaxWidth().clearAndSetSemantics {}) {
        Row(Modifier.fillMaxWidth()) {
            TickLabels(daily.ticks, DAY_PLOT)
            Canvas(Modifier.weight(1f).height(DAY_PLOT)) {
                gridlines(daily.ticks, palette.rule, palette.ruleStrong)
                val column = size.width / days.size.coerceAtLeast(1)
                val width = minOf(DAY_BAR.toPx(), column - BAR_GAP.toPx())
                days.forEachIndexed { index, day ->
                    bar(index * column + (column - width) / 2, width, day.levelBps, palette.chartOut, 3.dp.toPx())
                }
            }
        }
        Row(Modifier.padding(start = GUTTER, top = Spacing.C1)) {
            days.forEach { day ->
                Text(
                    axisDay(localDate(day.date)),
                    style = MaterialTheme.typography.labelSmall,
                    color = palette.ink3,
                    textAlign = TextAlign.Center,
                    maxLines = 1,
                    softWrap = false,
                    // A day's column is narrower than "25"; the label may spill past it,
                    // centred on its day, since its neighbours carry none.
                    modifier = Modifier.weight(1f).wrapContentWidth(unbounded = true),
                )
            }
        }
    }
}

/** A share of a whole as a bar on a track: at least 2dp, so a sliver still shows. */
@Composable
fun ShareBar(basisPoints: UShort, color: Color, thickness: Dp, modifier: Modifier = Modifier) {
    val fraction = (basisPoints.toInt() / FULL).coerceIn(0f, 1f)
    Box(modifier.fillMaxWidth().height(thickness).background(MoneytrackTheme.palette.sunk).clearAndSetSemantics {}) {
        Box(Modifier.fillMaxWidth(fraction).widthIn(min = 2.dp).height(thickness).background(color))
    }
}

/**
 * An account's balance from now to the end of the window as a stepped line: flat until each
 * planned row, then straight to the balance after it: the engraved walk. The zero line, a double
 * ink rule, is always on the scale, so a balance below zero is the line dropping under it into
 * vermilion cross-hatch; the lowest point gets a small seal.
 *
 * Silent to a screen reader: the planned rows listed under it are the same figures as text.
 */
@Composable
fun BalanceLine(outlook: OutlookDto, zone: ZoneId) {
    val palette = MoneytrackTheme.palette
    // Whole milliseconds subtracted before anything becomes a float: an epoch time held as
    // a float is minutes out.
    val from = Instant.parse(outlook.from).toEpochMilli()
    val span = (Instant.parse(outlook.until).toEpochMilli() - from).coerceAtLeast(1L).toFloat()
    Column(Modifier.fillMaxWidth().clearAndSetSemantics {}) {
        Box(Modifier.fillMaxWidth().height(LINE_PLOT)) {
            val zeroFromTop = LINE_PLOT - LINE_INSET - (LINE_PLOT - LINE_INSET * 2) * (outlook.zeroLevelBps.toInt() / FULL)
            Text(
                "0",
                style = MaterialTheme.typography.labelSmall,
                color = palette.ink,
                modifier = Modifier.offset(y = zeroFromTop - 7.dp),
            )
            Canvas(Modifier.fillMaxWidth().height(LINE_PLOT).padding(start = Spacing.C4)) {
                val inset = LINE_INSET.toPx()
                fun x(bookedAt: String): Float =
                    ((Instant.parse(bookedAt).toEpochMilli() - from).toFloat() / span).coerceIn(0f, 1f) * size.width
                fun y(level: UShort): Float = size.height - inset - level.toInt() / FULL * (size.height - inset * 2)

                val zero = y(outlook.zeroLevelBps)
                var level = y(outlook.startLevelBps)
                val line = Path().apply {
                    moveTo(0f, level)
                    outlook.points.forEach { point ->
                        val at = x(point.transaction.bookedAt)
                        lineTo(at, level)
                        level = y(point.levelBps)
                        lineTo(at, level)
                    }
                    lineTo(size.width, level)
                }
                // The area between the walk and zero: note-green hatching above, vermilion
                // cross-hatch below, so going under reads without colour too.
                val area = Path().apply {
                    addPath(line)
                    lineTo(size.width, zero)
                    lineTo(0f, zero)
                    close()
                }
                clipPath(area) {
                    clipRect(bottom = zero) { hatch(palette.note, 0f, size.width, HATCH_DEGREES, WALK_HATCH_GAP) }
                    clipRect(top = zero) {
                        hatch(palette.vermilion, 0f, size.width, HATCH_DEGREES, WALK_HATCH_GAP)
                        hatch(palette.vermilion, 0f, size.width, CROSS_HATCH_DEGREES, WALK_HATCH_GAP)
                    }
                }
                // Zero is a double rule in ink.
                val rule = 1.dp.toPx()
                val apart = 1.5.dp.toPx()
                drawLine(palette.ink, Offset(0f, zero - apart), Offset(size.width, zero - apart), strokeWidth = rule)
                drawLine(palette.ink, Offset(0f, zero + apart), Offset(size.width, zero + apart), strokeWidth = rule)
                clipRect(bottom = zero) { drawPath(line, palette.ink, style = Stroke(width = 2.dp.toPx())) }
                clipRect(top = zero) { drawPath(line, palette.vermilion, style = Stroke(width = 2.dp.toPx())) }

                // The lowest point gets a small seal.
                val low = outlook.points.firstOrNull { it.transaction.id == outlook.lowTransactionId }
                val dot = if (low == null) Offset(0f, y(outlook.startLevelBps)) else Offset(x(low.transaction.bookedAt), y(low.levelBps))
                drawCircle(palette.paper, radius = 7.dp.toPx(), center = dot)
                drawCircle(if (dot.y > zero) palette.vermilion else palette.ink, radius = 6.dp.toPx(), center = dot, style = Stroke(width = 2.dp.toPx()))
            }
        }
        Row(Modifier.fillMaxWidth().padding(start = Spacing.C4, top = Spacing.C1)) {
            Text("Today", style = MaterialTheme.typography.labelSmall, color = palette.ink3, modifier = Modifier.weight(1f))
            Text(shortDate(Instant.parse(outlook.until), zone), style = MaterialTheme.typography.labelSmall, color = palette.ink3)
        }
    }
}

/** The walk's hatching is spaced wider than a budget meter's: its area is large, and 4dp reads as solid. */
private val WALK_HATCH_GAP = 10.dp
