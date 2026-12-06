package gh.moneytrack.app.theme

import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * The Security Thread palette, one scheme per light, as `DESIGN.md` writes it.
 *
 * This file is the only place a colour literal is written. Every field is the token of the
 * same name in `design/tokens/tokens.css` (`--mt-ink-2` is [ink2], `--mt-plum-wash` is
 * [plumWash]), and each pair a screen sets text in was measured there against its own
 * background at 4.5:1 or better, so a value here is never nudged to make a layout work.
 * Change the token, then this.
 */
@Immutable
data class Palette(
    /** Security paper: the page. */
    val paper: Color,
    /** The one step up: navigation bar, sheets. */
    val surface: Color,
    /** The one step down: empty bar tracks, pressed states. */
    val sunk: Color,
    val ink: Color,
    /** Secondary text and meta lines. */
    val ink2: Color,
    /** The quietest text: day totals, captions, the by-hand mark. */
    val ink3: Color,
    /** Planned rows: a colour of its own, never a faded ink. */
    val inkFuture: Color,
    val rule: Color,
    /** Control strokes and switch tracks; clears 3:1 against [paper]. */
    val ruleStrong: Color,
    /** Intaglio green: the engraved field and the primary action. */
    val note: Color,
    /** The lit corner of the engraved field. */
    val note2: Color,
    val onNote: Color,
    /** Secondary text on the engraved field. */
    val onNote2: Color,
    /** Money in, always shown with a plus. */
    val income: Color,
    /** Awaiting your check, and the even-pace tick on a budget; nothing else. */
    val plum: Color,
    val plumWash: Color,
    val plumEdge: Color,
    /** The plum iris shift in the engraved field's top-right corner. Graphic only. */
    val iris: Color,
    /** The security thread down a checked row. A graphic, never text. */
    val gold: Color,
    /** The thread's leading highlight edge. */
    val goldHi: Color,
    /** The "Checked" proof word: the thread's colour, darkened to read as text. */
    val goldText: Color,
    /** Below zero, past a cap, an error, a destructive action. */
    val vermilion: Color,
    /**
     * Chart marks for money in and money out, and nothing else: never text. Money out is
     * slate, not vermilion, because spending is not an error. Every chart drawn with them
     * carries a key and its numbers as text.
     */
    val chartIn: Color,
    val chartOut: Color,
)

val LightPalette = Palette(
    paper = Color(0xFFE8EFE8),
    surface = Color(0xFFF5F8F4),
    sunk = Color(0xFFD9E3DA),
    ink = Color(0xFF0A1D16),
    ink2 = Color(0xFF2C463B),
    ink3 = Color(0xFF486156),
    inkFuture = Color(0xFF465C52),
    rule = Color(0xFFC5D3C8),
    ruleStrong = Color(0xFF74897B),
    note = Color(0xFF0E4A38),
    note2 = Color(0xFF13604A),
    onNote = Color(0xFFF2F6EE),
    onNote2 = Color(0xFFC4D9CC),
    income = Color(0xFF0E6A43),
    plum = Color(0xFF5A2770),
    plumWash = Color(0xFFECE2F0),
    plumEdge = Color(0xFF9D78AE),
    iris = Color(0xFF383757),
    gold = Color(0xFFB88A2A),
    goldHi = Color(0xFFE2BC5E),
    goldText = Color(0xFF775310),
    vermilion = Color(0xFFB0301B),
    chartIn = Color(0xFF0E6A43),
    chartOut = Color(0xFF5E6F8C),
)

/** The evening review: deep green paper, re-graded rather than inverted. */
val DarkPalette = Palette(
    paper = Color(0xFF0B1511),
    surface = Color(0xFF121F19),
    sunk = Color(0xFF1A2A23),
    ink = Color(0xFFE9F0EA),
    ink2 = Color(0xFFB7C7BD),
    ink3 = Color(0xFF8FA397),
    inkFuture = Color(0xFF95A89C),
    rule = Color(0xFF22342B),
    ruleStrong = Color(0xFF5A7064),
    note = Color(0xFF0D3A2C),
    note2 = Color(0xFF155642),
    onNote = Color(0xFFF2F6EE),
    onNote2 = Color(0xFFA9C6B5),
    income = Color(0xFF5CD39A),
    plum = Color(0xFFD2A6E4),
    plumWash = Color(0xFF251A2C),
    plumEdge = Color(0xFF7E5A92),
    iris = Color(0xFF3A1F48),
    gold = Color(0xFFC99A38),
    goldHi = Color(0xFFEBC873),
    goldText = Color(0xFFE3BF6A),
    vermilion = Color(0xFFFF7A5E),
    chartIn = Color(0xFF5CD39A),
    chartOut = Color(0xFF9AABC8),
)

/**
 * The palette mapped onto Material 3's roles, so the platform's own controls come out
 * painted in the world's colours without a custom component in sight.
 *
 * The primary action is note green. In the dark scheme the field's green is too deep to
 * read as a button on deep green paper, so primary lifts to the bright income green with
 * paper-dark text, as the references do. The selected segment is ink (secondary container),
 * and an error is vermilion on the plain paper: no colour takes a second job.
 */
fun Palette.toColorScheme(isDark: Boolean): ColorScheme {
    val base = if (isDark) darkColorScheme() else lightColorScheme()
    val action = if (isDark) income else note
    val onAction = if (isDark) paper else onNote
    return base.copy(
        primary = action,
        onPrimary = onAction,
        primaryContainer = action,
        onPrimaryContainer = onAction,
        inversePrimary = action,
        secondary = ink,
        onSecondary = paper,
        secondaryContainer = ink,
        onSecondaryContainer = paper,
        tertiary = plum,
        onTertiary = if (isDark) paper else onNote,
        tertiaryContainer = plumWash,
        onTertiaryContainer = ink,
        background = paper,
        onBackground = ink,
        surface = paper,
        onSurface = ink,
        surfaceVariant = sunk,
        onSurfaceVariant = ink2,
        surfaceTint = action,
        inverseSurface = ink,
        inverseOnSurface = paper,
        error = vermilion,
        onError = paper,
        errorContainer = paper,
        onErrorContainer = vermilion,
        // Control strokes and a field's underline; ruleStrong clears 3:1 on paper.
        outline = ruleStrong,
        outlineVariant = rule,
        surfaceBright = surface,
        // The navigation bar and sheets: the one step up.
        surfaceContainer = surface,
        surfaceContainerLow = surface,
        surfaceContainerLowest = paper,
        // Recessed tracks and pressed states: the one step down.
        surfaceContainerHigh = sunk,
        surfaceContainerHighest = sunk,
        surfaceDim = sunk,
    )
}

/** The marks Material has no role for. Read through [MoneytrackTheme.palette]. */
internal val LocalPalette = staticCompositionLocalOf { LightPalette }
