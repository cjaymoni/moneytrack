package gh.moneytrack.app.ui

import androidx.compose.ui.unit.dp

/**
 * The 4dp cell, as `DESIGN.md` names its steps. Every margin, padding and gap is one of
 * these: if a layout wants 13dp, the layout is wrong, not the scale.
 */
object Spacing {
    val C1 = 4.dp
    val C2 = 8.dp
    val C3 = 12.dp
    val C4 = 16.dp
    val C5 = 20.dp
    val C6 = 24.dp
    val C8 = 32.dp

    /** The horizontal gutter, the same on every screen. */
    val GUTTER = C5

    /** The floor for anything a finger presses: Android's 48dp, which also clears iOS's 44. */
    val TARGET = 48.dp

    /** The least room between two adjacent touch targets. */
    val TARGET_GAP = C2
}
