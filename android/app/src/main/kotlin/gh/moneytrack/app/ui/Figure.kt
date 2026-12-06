package gh.moneytrack.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import gh.moneytrack.app.theme.Hanken

/** The signs a figure can lead with. */
private val SIGNS = setOf(MINUS, "+", "-")

/**
 * [figure] with any leading sign set in the interface face: DESIGN.md's Grotesque Minus rule,
 * because Bodoni's minus is a hairline that disappears in sunlight. A hyphen is printed as the
 * true minus sign. Everything after the sign keeps the style it is drawn with.
 */
fun signedFigure(figure: String): AnnotatedString {
    val sign = figure.take(1)
    if (sign !in SIGNS) return AnnotatedString(figure)
    return buildAnnotatedString {
        withStyle(SpanStyle(fontFamily = Hanken, fontWeight = FontWeight.ExtraBold)) {
            append(if (sign == "-") MINUS else sign)
        }
        append(figure.drop(1))
    }
}

/**
 * A big Bodoni figure with its currency beside it, as the reference's `.mt-fig`: the currency
 * in the interface face at 18sp, quieter than the figure.
 */
@Composable
fun Figure(
    figure: String,
    currency: String,
    style: TextStyle,
    color: Color,
    currencyColor: Color,
    modifier: Modifier = Modifier,
) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        Text(
            currency,
            color = currencyColor,
            style = TextStyle(fontFamily = Hanken, fontWeight = FontWeight.Bold, fontSize = 18.sp, letterSpacing = 0.04.em),
            modifier = Modifier.alignByBaseline(),
        )
        Text(signedFigure(figure), style = style, color = color, modifier = Modifier.alignByBaseline())
    }
}
