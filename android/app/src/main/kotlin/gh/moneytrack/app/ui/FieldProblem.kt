package gh.moneytrack.app.ui

import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics

/**
 * What is wrong with a field, under it, in vermilion. Announced when it appears, so a refusal
 * is heard as well as seen. Nothing is drawn when there is no problem.
 */
@Composable
fun FieldProblem(problem: String?) {
    if (problem == null) return
    Text(
        problem,
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.error,
        modifier = Modifier
            .padding(top = Spacing.C1)
            .semantics { liveRegion = LiveRegionMode.Polite },
    )
}
