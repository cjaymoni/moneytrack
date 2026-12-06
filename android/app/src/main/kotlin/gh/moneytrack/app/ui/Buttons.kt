package gh.moneytrack.app.ui

import androidx.compose.material3.ButtonColors
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable

/**
 * A primary button's colours: intaglio green with paper text, DESIGN.md's `button-note`, and in
 * the dark scheme money-in green with near-black text, because a dark-green button on dark-green
 * paper would vanish. Both come through Material's primary role. One per view; disabled is
 * recessed paper and quiet ink, a colour of its own rather than a fade.
 */
@Composable
fun noteButton(): ButtonColors {
    val palette = gh.moneytrack.app.theme.MoneytrackTheme.palette
    return ButtonDefaults.buttonColors(
        containerColor = MaterialTheme.colorScheme.primary,
        contentColor = MaterialTheme.colorScheme.onPrimary,
        disabledContainerColor = palette.sunk,
        disabledContentColor = palette.ink3,
    )
}
