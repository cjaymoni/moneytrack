package gh.moneytrack.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import uniffi.mt_ffi.CategoryDto

/** How many categories show before "More categories": the web shows the same number. */
const val CHIPS_AT_FIRST = 7

/**
 * A row of category chips. One may be chosen, or none: pressing the chosen one again leaves
 * the row uncategorised, which is a real answer rather than an error.
 *
 * Only [CHIPS_AT_FIRST] show at first, with a button for the rest — a wall of thirteen
 * buttons is not the first thing someone should meet. The chosen one always shows, even
 * when it sits past the fold.
 *
 * @param categories already narrowed to one kind and put in order; see [ordered].
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CategoryChips(
    categories: List<CategoryDto>,
    byId: Map<String, CategoryDto>,
    chosenId: String?,
    onChoose: (String?) -> Unit,
    isEnabled: Boolean = true,
) {
    var isShowingAll by rememberSaveable { mutableStateOf(false) }
    val folded = categories.size > CHIPS_AT_FIRST && !isShowingAll
    val shown = if (!folded) {
        categories
    } else {
        val first = categories.take(CHIPS_AT_FIRST)
        val chosen = categories.firstOrNull { it.id == chosenId }
        if (chosen == null || chosen in first) first else first + chosen
    }

    Column {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP),
        ) {
            shown.forEach { category ->
                val isChosen = category.id == chosenId
                val name = fullName(category, byId)
                FilterChip(
                    selected = isChosen,
                    enabled = isEnabled,
                    onClick = { onChoose(if (isChosen) null else category.id) },
                    label = { Text(name, style = MaterialTheme.typography.bodyMedium) },
                    // The chosen category is oxblood: the mark being made.
                    colors = FilterChipDefaults.filterChipColors(
                        selectedContainerColor = MaterialTheme.colorScheme.primary,
                        selectedLabelColor = MaterialTheme.colorScheme.onPrimary,
                    ),
                    modifier = Modifier.semantics {
                        contentDescription = name
                        if (isChosen) stateDescription = "Chosen. Press again for no category"
                    },
                )
            }
        }
        if (categories.size > CHIPS_AT_FIRST) {
            TextButton(onClick = { isShowingAll = !isShowingAll }) {
                Text(if (isShowingAll) "Fewer categories" else "More categories")
            }
        }
    }
}
