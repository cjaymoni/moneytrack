package gh.moneytrack.app.ui

import androidx.compose.material3.ButtonColors
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable

/**
 * A primary button's colours: stencil ink with oat text, as DESIGN.md's `button-primary`.
 * The platform's default would be oxblood, which is kept for the mark being made and the
 * limit crossed — the add button on the ledger, a meter past its limit — not for every Save.
 */
@Composable
fun inkButton(): ButtonColors =
    ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.secondary, contentColor = MaterialTheme.colorScheme.onSecondary)
