package gh.moneytrack.app.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import gh.moneytrack.app.R

/**
 * Hanken Grotesk, the interface face: every word in the app. One variable file, cut at the
 * weights the ramp uses. Its digits are tabular by default, so row amounts stack.
 *
 * It has no ɔ, ɛ or ₵: Android sets those few glyphs in the system face. Recorded in
 * `design/ADAPTIVE.md` as an open item.
 */
val Hanken = FontFamily(
    hanken(FontWeight.Normal),
    hanken(FontWeight.SemiBold),
    hanken(FontWeight.Bold),
    hanken(FontWeight.ExtraBold),
)

@OptIn(androidx.compose.ui.text.ExperimentalTextApi::class)
private fun hanken(weight: FontWeight) = Font(
    resId = R.font.hanken_grotesk,
    weight = weight,
    variationSettings = FontVariation.Settings(FontVariation.weight(weight.weight)),
)

/** Bodoni Moda's optical size that keeps its hairlines in sunlight: DESIGN.md's Low-Contrast Cut. */
private const val LOW_CONTRAST_OPSZ = 11f

/**
 * Bodoni Moda, for big figures only (DESIGN.md's Figures Only rule), pinned to the low-contrast
 * optical size. A leading minus is never set in it: see [gh.moneytrack.app.ui.Figure].
 */
val Bodoni = FontFamily(bodoni(FontWeight.Bold), bodoni(FontWeight.ExtraBold))

@OptIn(androidx.compose.ui.text.ExperimentalTextApi::class)
private fun bodoni(weight: FontWeight) = Font(
    resId = R.font.bodoni_moda,
    weight = weight,
    variationSettings = FontVariation.Settings(
        FontVariation.weight(weight.weight),
        FontVariation.Setting("opsz", LOW_CONTRAST_OPSZ),
    ),
)

/** Tabular, lining figures, so decimal points stack and a balance never shimmers. */
private const val FIGURES = "tnum, lnum"

private fun style(
    size: Float,
    weight: FontWeight,
    tracking: Float = 0f,
    leading: Float? = null,
    family: FontFamily = Hanken,
) = TextStyle(
    fontFamily = family,
    fontWeight = weight,
    fontSize = size.sp,
    letterSpacing = tracking.em,
    lineHeight = leading?.let { (size * it).sp } ?: TextStyle.Default.lineHeight,
    fontFeatureSettings = FIGURES,
)

/**
 * `DESIGN.md`'s ramp on Material's roles. The display and headline roles hold figures only and
 * are Bodoni; everything else is Hanken. Sizes are `sp`, so they follow the system font scale;
 * nothing that carries state is under 11.
 */
private val MoneytrackType = Typography(
    // Amount entry: the figure being typed.
    displayMedium = style(76f, FontWeight.ExtraBold, tracking = -0.025f, leading = 0.95f, family = Bodoni),
    // Amount hero: the balance on the field, what's left on Budgets.
    displaySmall = style(60f, FontWeight.ExtraBold, tracking = -0.02f, leading = 0.95f, family = Bodoni),
    // Amount large: Outlook's lowest point, sheet totals.
    headlineMedium = style(54f, FontWeight.ExtraBold, tracking = -0.02f, leading = 1f, family = Bodoni),
    // Amount medium: a budget's left-over or overspend.
    headlineSmall = style(26f, FontWeight.ExtraBold, tracking = -0.01f, family = Bodoni),
    // Title: the screen name in the top bar.
    titleLarge = style(19f, FontWeight.Bold, tracking = -0.005f),
    // Amount: a ledger row's figure, which stays in the interface face.
    titleMedium = style(16.5f, FontWeight.Bold, tracking = -0.005f),
    // Row label: who the money went to or came from.
    titleSmall = style(15.5f, FontWeight.SemiBold, leading = 1.25f),
    bodyLarge = style(15f, FontWeight.Normal, leading = 1.4f),
    // Body: explanatory text.
    bodyMedium = style(14.5f, FontWeight.Normal, leading = 1.4f),
    // Body small: row subs, day totals, captions.
    bodySmall = style(13f, FontWeight.SemiBold, leading = 1.4f),
    // Button labels.
    labelLarge = style(15f, FontWeight.Bold),
    labelMedium = style(12f, FontWeight.SemiBold),
    // Proof and micro: 12 is the quietest register; 11 is the floor, not a style.
    labelSmall = style(12f, FontWeight.Bold, tracking = 0.02f),
)

/** The world's radii for painted blocks; Material's own components keep their pill buttons. */
private val MoneytrackShapes = Shapes(
    small = RoundedCornerShape(10.dp),
    medium = RoundedCornerShape(14.dp),
    large = RoundedCornerShape(22.dp),
)

/** The app's theme: Material 3, painted with the Security Thread tokens. */
@Composable
fun MoneytrackTheme(isDark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val palette = if (isDark) DarkPalette else LightPalette
    CompositionLocalProvider(LocalPalette provides palette) {
        MaterialTheme(
            colorScheme = palette.toColorScheme(isDark),
            typography = MoneytrackType,
            shapes = MoneytrackShapes,
            content = content,
        )
    }
}

/** Reaches the marks Material has no role for: the thread's gold, plum, vermilion, future ink. */
object MoneytrackTheme {
    val palette: Palette
        @Composable @ReadOnlyComposable get() = LocalPalette.current
}
