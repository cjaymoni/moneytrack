package gh.moneytrack.app.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import gh.moneytrack.app.R

/**
 * Archivo, bundled rather than fetched, as one variable file cut at the three weights the
 * system uses. The file is the full Google Fonts build, not a Latin subset: Ghanaian names
 * carry ɔ and ɛ, and a subset would set them in a fallback face mid-word.
 */
private val Archivo = FontFamily(
    archivo(FontWeight.Normal),
    archivo(FontWeight.Medium),
    archivo(FontWeight.SemiBold),
)

@OptIn(androidx.compose.ui.text.ExperimentalTextApi::class)
private fun archivo(weight: FontWeight) = Font(
    resId = R.font.archivo,
    weight = weight,
    variationSettings = FontVariation.Settings(FontVariation.weight(weight.weight)),
)

/** Every figure, everywhere, is tabular, so decimal points stack and a balance never shimmers. */
private const val TABULAR = "tnum"

private fun style(size: Float, weight: FontWeight, tracking: Float = 0f, leading: Float? = null) =
    TextStyle(
        fontFamily = Archivo,
        fontWeight = weight,
        fontSize = size.sp,
        letterSpacing = tracking.em,
        lineHeight = leading?.let { (size * it).sp } ?: TextStyle.Default.lineHeight,
        fontFeatureSettings = TABULAR,
    )

/**
 * `DESIGN.md`'s ramp on Material's roles. Sizes are `sp`, so they follow the system font
 * scale; nothing here that carries state is under 11.
 */
private val MoneytrackType = Typography(
    // Amount hero: the one monumental figure on a screen.
    displaySmall = style(54f, FontWeight.SemiBold, tracking = -0.035f, leading = 0.96f),
    // Amount large: sheet totals.
    headlineMedium = style(34f, FontWeight.SemiBold, tracking = -0.035f),
    // Title: the screen name in the top bar.
    titleLarge = style(19f, FontWeight.SemiBold, tracking = -0.012f),
    // Amount: a ledger row's figure.
    titleMedium = style(16f, FontWeight.SemiBold, tracking = -0.02f),
    // Row label, a little off the ramp by design so three facts fit a one-handed row.
    titleSmall = style(14.5f, FontWeight.Medium),
    bodyLarge = style(15f, FontWeight.Normal, leading = 1.42f),
    bodyMedium = style(13.5f, FontWeight.Normal, leading = 1.35f),
    // The counterparty sub-line and the date gutter.
    bodySmall = style(11.5f, FontWeight.Normal),
    labelLarge = style(13.5f, FontWeight.SemiBold),
    labelMedium = style(12f, FontWeight.Medium),
    // Micro: the quietest register; 11 is the floor, not a style.
    labelSmall = style(12f, FontWeight.Medium),
)

/** The app's theme: Material 3, painted with the Cocoa Grade Stencil tokens. */
@Composable
fun MoneytrackTheme(isDark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val palette = if (isDark) DarkPalette else LightPalette
    CompositionLocalProvider(LocalPalette provides palette) {
        MaterialTheme(
            colorScheme = palette.toColorScheme(isDark),
            typography = MoneytrackType,
            content = content,
        )
    }
}

/** Reaches the marks Material has no role for: income, await, future ink, the strong rule. */
object MoneytrackTheme {
    val palette: Palette
        @Composable @ReadOnlyComposable get() = LocalPalette.current
}
