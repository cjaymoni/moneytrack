package gh.moneytrack.app.ui

import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.unit.dp
import gh.moneytrack.app.theme.Palette
import kotlin.math.floor

/**
 * What runs down a row's thread lane: DESIGN.md's signature. Unchecked rows get nothing, and
 * the break is the message.
 */
enum class ThreadMark {
    /** A person checked it against a message or a statement: gold windows. */
    CHECKED,

    /** Typed or confirmed by a person: a plain ink line. */
    BY_HAND,

    /** Still expected: dots. */
    PLANNED,

    /** Waiting for a person's check: a plum dashed stub, nearer the edge of a plum-wash card. */
    WAITING,

    /** Nobody has settled it. */
    NONE,
}

/** The thread lane's centre, from the row's left edge. */
val THREAD_X = 26.dp

/** The waiting stub's line, from the left edge of its plum-wash card. */
val WAITING_X = 14.dp

/** Where row text starts, so the thread always has its own lane. */
val TEXT_X = 52.dp

/** The weave runs in this many visible steps, the windows appearing one by one. */
const val WEAVE_STEPS = 7

/** The weave's length, `--mt-weave`. */
const val WEAVE_MILLIS = 560

/** The proof word's print, `--mt-print`. */
const val PRINT_MILLIS = 400

/**
 * How much of the thread shows at [progress] through the weave: CSS's `steps(7, end)`, so the
 * thread grows in whole windows and is complete only at the end.
 */
fun wovenFraction(progress: Float): Float {
    val clamped = progress.coerceIn(0f, 1f)
    if (clamped >= 1f) return 1f
    return floor(clamped * WEAVE_STEPS) / WEAVE_STEPS
}

private val WINDOW_W = 5.dp
private val WINDOW_ON = 9.dp
private val WINDOW_OFF = 6.dp
private val HIGHLIGHT_W = 1.5.dp
private val LINE_W = 2.dp
private val DOT_ON = 2.dp
private val DOT_OFF = 4.dp
private val STUB_ON = 3.dp
private val STUB_OFF = 4.dp

/**
 * Draws [mark] down the thread lane behind a row. [woven] is the weave's progress, 0 to 1,
 * read at draw time so animating it redraws without recomposing.
 */
fun Modifier.securityThread(mark: ThreadMark, palette: Palette, woven: () -> Float = { 1f }): Modifier {
    if (mark == ThreadMark.NONE) return this
    return drawBehind {
        val shown = size.height * wovenFraction(woven())
        if (shown <= 0f) return@drawBehind
        clipRect(bottom = shown) {
            when (mark) {
                ThreadMark.CHECKED -> drawWindows(palette)
                ThreadMark.BY_HAND -> drawLine(palette.ink2, Offset(THREAD_X.toPx(), 0f), Offset(THREAD_X.toPx(), size.height), LINE_W.toPx())
                ThreadMark.PLANNED -> drawDashes(palette.ruleStrong, THREAD_X.toPx(), DOT_ON.toPx(), DOT_OFF.toPx())
                ThreadMark.WAITING -> drawDashes(palette.plumEdge, WAITING_X.toPx(), STUB_ON.toPx(), STUB_OFF.toPx())
                ThreadMark.NONE -> Unit
            }
        }
    }
}

private fun DrawScope.drawWindows(palette: Palette) {
    val width = WINDOW_W.toPx()
    val left = THREAD_X.toPx() - width / 2
    val on = WINDOW_ON.toPx()
    val period = on + WINDOW_OFF.toPx()
    var top = 0f
    while (top < size.height) {
        val height = minOf(on, size.height - top)
        drawRect(palette.gold, Offset(left, top), Size(width, height))
        drawRect(palette.goldHi, Offset(left, top), Size(HIGHLIGHT_W.toPx(), height))
        top += period
    }
}

private fun DrawScope.drawDashes(color: Color, centre: Float, on: Float, off: Float) {
    val width = LINE_W.toPx()
    val left = centre - width / 2
    var top = 0f
    while (top < size.height) {
        drawRect(color, Offset(left, top), Size(width, minOf(on, size.height - top)))
        top += on + off
    }
}
