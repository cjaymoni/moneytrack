package gh.moneytrack.app.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * The Cocoa Grade Stencil palette, one scheme per light, as `DESIGN.md` writes it.
 *
 * This file is the only place a colour literal is written. Every value is the token of the
 * same name in `design/tokens/tokens.css`, and each pair a screen sets text in was measured
 * there against its own background at 4.5:1 or better — so a value here is never nudged to
 * make a layout work. Change the token, then this.
 */
@Immutable
data class Palette(
    val ground: Color,
    val surface: Color,
    val sunk: Color,
    val ink: Color,
    val inkSecondary: Color,
    val inkMuted: Color,
    /** Pending and future rows: a colour of its own, never a faded ink. */
    val inkFuture: Color,
    val rule: Color,
    val ruleStrong: Color,
    /** The mark being made or the limit crossed: today's rule, the primary action, errors. */
    val grade: Color,
    /** Money in, and nothing else. */
    val income: Color,
    /** Awaiting your check, and nothing else. */
    val await: Color,
    val awaitWash: Color,
    val awaitEdge: Color,
    /**
     * Chart marks for money in and money out, and nothing else: never text. Validated as a
     * pair, and money out sits under 3:1 on light, so every chart drawn with them carries a
     * key and its numbers as text.
     */
    val chartIn: Color,
    val chartOut: Color,
)

val LightPalette = Palette(
    ground = Color(0xFFEFE7D7),
    surface = Color(0xFFF7F2E7),
    sunk = Color(0xFFE5DAC3),
    ink = Color(0xFF17150F),
    inkSecondary = Color(0xFF4A4438),
    inkMuted = Color(0xFF6B6454),
    inkFuture = Color(0xFF655E4E),
    rule = Color(0xFFD1C5AD),
    ruleStrong = Color(0xFFB6A789),
    grade = Color(0xFF8C3A1E),
    income = Color(0xFF2F5B42),
    await = Color(0xFF854B0E),
    awaitWash = Color(0xFFEADBC2),
    awaitEdge = Color(0xFFC2762B),
    chartIn = Color(0xFF16784A),
    chartOut = Color(0xFFD58A3A),
)

/** The evening review: roasted and warm-black, re-graded rather than inverted. */
val DarkPalette = Palette(
    ground = Color(0xFF141210),
    surface = Color(0xFF1D1A16),
    sunk = Color(0xFF0E0C0A),
    ink = Color(0xFFF2EADA),
    inkSecondary = Color(0xFFBAB1A0),
    inkMuted = Color(0xFF948B7A),
    inkFuture = Color(0xFF948B7A),
    rule = Color(0xFF332E26),
    ruleStrong = Color(0xFF4A4337),
    grade = Color(0xFFD9704A),
    income = Color(0xFF6FB98E),
    await = Color(0xFFE0A253),
    awaitWash = Color(0xFF2A2219),
    awaitEdge = Color(0xFFB4791F),
    chartIn = Color(0xFF41A66F),
    chartOut = Color(0xFFA85F24),
)

/**
 * The palette mapped onto Material 3's roles, so the platform's own controls come out
 * painted in the world's colours without a custom component in sight.
 *
 * Roles M3 would fill with an accent of its own are pinned to a token that already carries
 * that job: the selected segment is ink (secondary container), the primary action is
 * oxblood, and an error is oxblood on the plain ground — there is no fourth colour.
 */
fun Palette.toColorScheme(isDark: Boolean): ColorScheme {
    val base = if (isDark) darkColorScheme() else lightColorScheme()
    return base.copy(
        primary = grade,
        onPrimary = ground,
        primaryContainer = grade,
        onPrimaryContainer = ground,
        inversePrimary = grade,
        secondary = ink,
        onSecondary = ground,
        secondaryContainer = ink,
        onSecondaryContainer = ground,
        tertiary = income,
        onTertiary = ground,
        tertiaryContainer = income,
        onTertiaryContainer = ground,
        background = ground,
        onBackground = ink,
        surface = ground,
        onSurface = ink,
        surfaceVariant = sunk,
        onSurfaceVariant = inkSecondary,
        surfaceTint = grade,
        inverseSurface = ink,
        inverseOnSurface = ground,
        error = grade,
        onError = ground,
        errorContainer = ground,
        onErrorContainer = grade,
        // A field's underline is its only edge, so it takes gutter ink to clear 3:1.
        outline = inkMuted,
        outlineVariant = rule,
        surfaceBright = surface,
        // The navigation bar and sheets: the one step up.
        surfaceContainer = surface,
        surfaceContainerLow = surface,
        surfaceContainerLowest = ground,
        // Recessed fields and pressed states: the one step down.
        surfaceContainerHigh = sunk,
        surfaceContainerHighest = sunk,
        surfaceDim = sunk,
    )
}

/** The marks Material has no role for. Read through [MoneytrackTheme.palette]. */
internal val LocalPalette = staticCompositionLocalOf { LightPalette }
