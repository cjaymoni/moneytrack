package gh.moneytrack.app.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import gh.moneytrack.app.theme.Bodoni
import gh.moneytrack.app.theme.MoneytrackTheme
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.sin
import kotlin.math.tan

// The engraved linework of the Security Thread world, ported from `design/tokens/guilloche.js`.
// Every rosette, band, seal and pin is one hypotrochoid, drawn, never shipped as an image.
// All of it is decoration: none of it carries meaning a screen reader needs.

/** One hypotrochoid: radii and pen of the curve, in the reference's 200-unit box. */
data class Hypotrochoid(val fixed: Float, val rolling: Float, val pen: Float, val turns: Int) {
    init {
        require(rolling > 0f) { "a hypotrochoid needs a rolling circle wider than nothing, got $rolling" }
        require(turns > 0) { "a hypotrochoid needs at least one turn, got $turns" }
    }
}

/**
 * The points of [curve], a circle of radius `rolling` rolling inside one of radius `fixed`,
 * pen at `pen`, sampled [steps] times, centred on the origin.
 *
 * @throws IllegalArgumentException if [steps] is not positive.
 */
fun hypotrochoidPoints(curve: Hypotrochoid, steps: Int): List<Offset> {
    require(steps > 0) { "a hypotrochoid needs at least one step, got $steps" }
    val (fixed, rolling, pen, turns) = curve
    val inner = fixed - rolling
    return (0..steps).map { i ->
        val t = i.toDouble() / steps * 2 * PI * turns
        Offset(
            (inner * cos(t) + pen * cos(inner / rolling * t)).toFloat(),
            (inner * sin(t) - pen * sin(inner / rolling * t)).toFloat(),
        )
    }
}

/** The reference box every curve is specified in: -100..100 on both axes. */
private const val BOX = 200f

/** The header rosette's three layers, outermost strongest, as the reference draws it. */
private val ROSETTE = listOf(Hypotrochoid(60f, 21f, 38f, 7), Hypotrochoid(72f, 27f, 30f, 9), Hypotrochoid(48f, 15f, 34f, 5))
private const val ROSETTE_STEPS = 900

/** The ring of a seal or a pin. */
private val RING = Hypotrochoid(96f, 8f, 14f, 8)
private const val RING_STEPS = 600

private fun pathOf(points: List<Offset>, scale: Float, centre: Offset): Path = Path().apply {
    points.forEachIndexed { index, point ->
        val x = centre.x + point.x * scale
        val y = centre.y + point.y * scale
        if (index == 0) moveTo(x, y) else lineTo(x, y)
    }
}

/**
 * Draws the rosette behind whatever this modifies, without taking up room: a [diameter]-wide
 * rosette whose top-right corner sits [overhang] past the right edge and [drop] below the top,
 * stroked in Engraved Mist. Drawn rather than laid out, so it never sizes the field.
 */
@Composable
fun Modifier.rosette(diameter: Dp, overhang: Dp, drop: Dp): Modifier {
    val mist = MoneytrackTheme.palette.onNote2
    val layers = remember { ROSETTE.map { hypotrochoidPoints(it, ROSETTE_STEPS) } }
    return drawBehind {
        val across = diameter.toPx()
        val scale = across / BOX
        val centre = Offset(size.width + overhang.toPx() - across / 2, drop.toPx() + across / 2)
        layers.forEachIndexed { index, points ->
            drawPath(
                pathOf(points, scale, centre),
                color = mist,
                alpha = ROSETTE_ALPHA * (1f - index * 0.2f),
                style = Stroke(width = 0.6.dp.toPx()),
            )
        }
    }
}

private const val ROSETTE_ALPHA = 0.32f

/** The six-line wave band that closes the engraved field. */
@Composable
fun WaveBand(modifier: Modifier = Modifier) {
    val mist = MoneytrackTheme.palette.onNote2
    Canvas(modifier.clearAndSetSemantics {}) {
        // The reference draws in px on a 22-tall band; scale its y to the band drawn here.
        val unit = size.height / BAND_HEIGHT
        for (line in 0 until BAND_LINES) {
            val path = Path()
            var x = 0f
            while (x <= size.width) {
                val u = x / unit
                val y = BAND_HEIGHT / 2 + sin(u / 9 + line * 0.9f) * (5 + line * 0.6f) * cos(u / 61)
                if (x == 0f) path.moveTo(x, y * unit) else path.lineTo(x, y * unit)
                x += BAND_STEP * unit
            }
            drawPath(path, color = mist, alpha = 0.7f, style = Stroke(width = 0.8.dp.toPx()))
        }
    }
}

private const val BAND_HEIGHT = 22f
private const val BAND_LINES = 6
private const val BAND_STEP = 3f

/**
 * An engraved seal: the hypotrochoid ring, with [letter] in Bodoni at its centre when there is
 * one. With [isPin] it is a filled disc behind the ring instead, the cap pin on a budget.
 */
@Composable
fun Seal(size: Dp, color: Color, modifier: Modifier = Modifier, letter: String? = null, isPin: Boolean = false) {
    val paper = MoneytrackTheme.palette.paper
    val ring = remember { hypotrochoidPoints(RING, RING_STEPS) }
    Box(modifier.size(size).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
        Canvas(Modifier.size(size)) {
            val scale = this.size.minDimension / BOX
            if (isPin) drawCircle(paper, radius = 98f * scale)
            drawPath(pathOf(ring, scale, center), color = color, style = Stroke(width = (if (isPin) 8f else 6f) * scale))
        }
        if (letter != null) {
            Text(
                letter,
                color = color,
                style = TextStyle(fontFamily = Bodoni, fontWeight = FontWeight.ExtraBold, fontSize = (size.value * 0.42f).sp),
            )
        }
    }
}

/**
 * Paints the engraved field: intaglio green lit from its top-left corner, with the iris shift
 * into plum in the top-right, as the reference's `.mt-note`.
 */
@Composable
fun Modifier.engravedField(): Modifier {
    val palette = MoneytrackTheme.palette
    return drawBehind {
        drawRect(fieldBrush(palette.note2, palette.note))
        drawRect(Brush.radialGradient(listOf(palette.iris, Color.Transparent), center = Offset(size.width, 0f), radius = size.width * IRIS_REACH))
    }
}

/** CSS's `linear-gradient(160deg, note-2, note 55%)`, sized to the box it fills. */
private fun DrawScope.fieldBrush(lit: Color, field: Color): Brush {
    val angle = Math.toRadians(FIELD_ANGLE)
    val dx = sin(angle).toFloat()
    val dy = -cos(angle).toFloat()
    // CSS sets the gradient line's length so its ends touch the box's far corners.
    val half = (abs(size.width * dx) + abs(size.height * dy)) / 2
    val start = Offset(center.x - dx * half, center.y - dy * half)
    val end = Offset(center.x + dx * half, center.y + dy * half)
    return Brush.linearGradient(0f to lit, FIELD_LIT_STOP to field, start = start, end = end)
}

private const val FIELD_ANGLE = 160.0
private const val FIELD_LIT_STOP = 0.55f

/** The iris reaches 60% of a radius 1.2 widths long, as the reference's radial gradient. */
private const val IRIS_REACH = 0.72f

/** Engraved hatching's angle from the x axis: spend on a budget, money above zero on the walk. */
const val HATCH_DEGREES = 115f

/** The second pass that makes a cross-hatch: past a cap, below zero. */
const val CROSS_HATCH_DEGREES = 65f

private val HATCH_GAP = 4.dp
private val HATCH_STROKE = 1.2.dp

/**
 * Engraved hatching across the full height of the current clip, between [from] and [to] on the
 * x axis, lines at [degrees] from it. Draw it twice at [HATCH_DEGREES] and [CROSS_HATCH_DEGREES]
 * for a cross-hatch. [gap] is the distance between lines along the x axis: open it up for a
 * large area, where the default reads as a solid block.
 */
fun DrawScope.hatch(colour: Color, from: Float, to: Float, degrees: Float, gap: Dp = HATCH_GAP) {
    if (to <= from) return
    clipRect(left = from, right = to) {
        val step = gap.toPx()
        val run = size.height / tan(Math.toRadians(degrees.toDouble())).toFloat()
        val reach = abs(run)
        var x = from - reach - step
        while (x < to + reach) {
            drawLine(colour, Offset(x, size.height), Offset(x + run, 0f), strokeWidth = HATCH_STROKE.toPx())
            x += step
        }
    }
}
