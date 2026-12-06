package gh.moneytrack.app.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import gh.moneytrack.app.theme.MoneytrackTheme
import uniffi.mt_ffi.CategoryDto

/** How many categories show before "More categories". */
const val CHIPS_AT_FIRST = 7

/**
 * Category choice as engraved seal buttons, four to a row. One may be chosen, or none: pressing the chosen one again leaves
 * the row uncategorised, which is a real answer rather than an error.
 *
 * Only [CHIPS_AT_FIRST] show at first, with a button for the rest — a wall of thirteen
 * seals is not the first thing someone should meet. The chosen one always shows, even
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
            verticalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP),
            maxItemsInEachRow = SEALS_PER_ROW,
        ) {
            shown.forEach { category ->
                val isChosen = category.id == chosenId
                SealButton(
                    name = fullName(category, byId),
                    initial = sealInitial(category.name),
                    isChosen = isChosen,
                    isEnabled = isEnabled,
                    onClick = { onChoose(if (isChosen) null else category.id) },
                    modifier = Modifier.weight(1f),
                )
            }
            // Keep the last row's seals the width of the rest.
            repeat((SEALS_PER_ROW - shown.size % SEALS_PER_ROW) % SEALS_PER_ROW) { Spacer(Modifier.weight(1f)) }
        }
        if (categories.size > CHIPS_AT_FIRST) {
            TextButton(onClick = { isShowingAll = !isShowingAll }) {
                Text(if (isShowingAll) "Fewer categories" else "More categories")
            }
        }
    }
}

/** Seal buttons in each row: four, as the reference lays them out on a phone. */
private const val SEALS_PER_ROW = 4

private val SEAL_HEIGHT = 80.dp
private val SEAL_RING = 34.dp
private val SEAL_CORNER = 16.dp

/** How much note green tints a chosen seal button. */
private const val CHOSEN_TINT = 0.10f

/** The letter engraved in a category's seal: the first letter of its own name, capitalised. */
fun sealInitial(name: String): String =
    name.trim().firstOrNull()?.uppercaseChar()?.toString() ?: "·"

/**
 * One category as a seal button: an engraved ring with its initial over the name, on raised
 * paper. Chosen, its ring and edge turn note green over a light note tint.
 */
@Composable
private fun SealButton(
    name: String,
    initial: String,
    isChosen: Boolean,
    isEnabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val palette = MoneytrackTheme.palette
    // The chosen colour is primary: note green in light, money-in green in dark, where note
    // green would vanish into the paper.
    val chosen = MaterialTheme.colorScheme.primary
    val shape = RoundedCornerShape(SEAL_CORNER)
    Surface(
        onClick = onClick,
        enabled = isEnabled,
        shape = shape,
        color = if (isChosen) chosen.copy(alpha = CHOSEN_TINT).compositeOver(palette.surface) else palette.surface,
        border = if (isChosen) BorderStroke(1.5.dp, chosen) else BorderStroke(1.dp, palette.rule),
        modifier = modifier
            .heightIn(min = SEAL_HEIGHT)
            .semantics {
                contentDescription = name
                if (isChosen) stateDescription = "Chosen. Press again for no category"
            },
    ) {
        Column(
            Modifier.padding(horizontal = Spacing.C1, vertical = Spacing.C2),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Spacing.C1),
        ) {
            Seal(SEAL_RING, if (isChosen) chosen else palette.ink, letter = initial)
            Text(
                name,
                style = MaterialTheme.typography.bodySmall,
                color = if (isEnabled) palette.ink else palette.ink3,
                textAlign = TextAlign.Center,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
