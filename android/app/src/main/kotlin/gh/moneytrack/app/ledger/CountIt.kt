package gh.moneytrack.app.ledger

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.TypedAmount
import gh.moneytrack.app.ui.balanceText
import gh.moneytrack.app.ui.inkButton
import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.app.ui.reported
import gh.moneytrack.app.ui.signedText
import gh.moneytrack.app.ui.typedAmount
import gh.moneytrack.core.Ledger
import java.time.Clock
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mt_ffi.MoneyDto
import uniffi.mt_ffi.ReconciledDto

/** What a count came to, as the form says it. */
sealed interface CountResult {
    /** The count agreed with the ledger: nothing was written. */
    data class Agreed(val counted: MoneyDto) : CountResult

    /** An adjustment was written; [adjustmentId] is what Undo deletes. */
    data class Adjusted(val ledger: MoneyDto, val counted: MoneyDto, val signed: String, val adjustmentId: String) : CountResult

    /** The adjustment was taken back. */
    data object Undone : CountResult
}

/** The "Count it" form under one account's balance. */
data class CountState(
    val isOpen: Boolean = false,
    val typed: String = "",
    val isSaving: Boolean = false,
    val problem: String? = null,
    val result: CountResult? = null,
    val isUndoing: Boolean = false,
)

/** The sentence a count ends with, in the web's words. */
fun countSentence(result: CountResult): String = when (result) {
    is CountResult.Agreed -> "Already right: the balance here is also ${balanceText(result.counted)} ${result.counted.currency}."
    is CountResult.Adjusted ->
        "The balance here was ${balanceText(result.ledger)}; you entered ${balanceText(result.counted)}. " +
            "Added an adjustment of ${result.signed}."
    CountResult.Undone -> "Undone. The balance is back to what it was."
}

/** What a count found, as a [CountResult]. */
fun countResult(found: ReconciledDto): CountResult {
    val adjustment = found.adjustment ?: return CountResult.Agreed(found.counted)
    return CountResult.Adjusted(
        ledger = found.ledger,
        counted = found.counted,
        signed = signedText(adjustment.amount, adjustment.direction),
        adjustmentId = adjustment.id,
    )
}

/**
 * Counting one account: what is really in it now, and the one adjustment that makes the
 * ledger agree, which can be taken back.
 */
class CountItViewModel(
    private val ledger: Ledger,
    private val accountId: String,
    private val currency: String,
    private val clock: Clock = Clock.systemDefaultZone(),
) : ViewModel() {
    private val mutableState = MutableStateFlow(CountState())
    val state: StateFlow<CountState> = mutableState.asStateFlow()

    fun open() = mutableState.update { it.copy(isOpen = true) }

        /** Folds the form away. The last result is kept, and shown again when it reopens, as on the web. */
    fun close() = mutableState.update { it.copy(isOpen = false, problem = null) }

    fun setTyped(typed: String) = mutableState.update { it.copy(typed = typed, problem = null) }

    /** Counts the account at what was typed. A negative count is an overdrawn account. */
    fun count() {
        val current = mutableState.value
        if (current.isSaving) return
        val minorUnits = when (val amount = typedAmount(current.typed, currency)) {
            is TypedAmount.Refused -> return mutableState.update { it.copy(problem = amount.problem) }
            is TypedAmount.Read -> amount.minorUnits
        }
        mutableState.update { it.copy(isSaving = true, problem = null) }
        viewModelScope.launch {
            try {
                val found = ledger.reconcile(accountId, MoneyDto(minorUnits, currency), clock.instant())
                mutableState.update { it.copy(isSaving = false, typed = "", result = countResult(found)) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableState.update {
                    it.copy(isSaving = false, problem = refusalOr(failure, "The balance was not updated. Try again.", "count account $accountId"))
                }
            }
        }
    }

    /** Takes back the adjustment the last count wrote. */
    fun undo() {
        val adjusted = mutableState.value.result as? CountResult.Adjusted ?: return
        if (mutableState.value.isUndoing) return
        mutableState.update { it.copy(isUndoing = true, problem = null) }
        viewModelScope.launch {
            try {
                ledger.deleteTransaction(adjusted.adjustmentId)
                mutableState.update { it.copy(isUndoing = false, result = CountResult.Undone) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableState.update {
                    it.copy(isUndoing = false, problem = reported("It was not taken back. Try again.", "undo adjustment ${adjusted.adjustmentId}", failure))
                }
            }
        }
    }
}

/** "Balance wrong? Correct it", under the balance. */
@Composable
fun CountIt(viewModel: CountItViewModel, accountName: String, currency: String, balanceNow: String) {
    val state by viewModel.state.collectAsStateWithLifecycle()
    Column(Modifier.padding(top = Spacing.C2), verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        if (!state.isOpen) {
            TextButton(onClick = viewModel::open) { Text("Balance wrong? Correct it") }
        } else {
            Column(
                verticalArrangement = Arrangement.spacedBy(Spacing.C2),
                modifier = Modifier.semantics { contentDescription = "Update the balance of $accountName" },
            ) {
                OutlinedTextField(
                    value = state.typed,
                    onValueChange = viewModel::setTyped,
                    label = { Text("What's actually in it now, $currency") },
                    placeholder = { Text(balanceNow) },
                    singleLine = true,
                    isError = state.problem != null,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth(),
                )
                Text(
                    "Check your wallet, MoMo or bank app. If it's different from the balance here, we add one adjustment so the two match.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MoneytrackTheme.palette.inkSecondary,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
                    TextButton(onClick = viewModel::close) { Text("Close") }
                    Button(
                        onClick = viewModel::count,
                        enabled = !state.isSaving,
                        colors = inkButton(),
                        modifier = Modifier.weight(1f),
                    ) { Text(if (state.isSaving) "Checking" else "Update") }
                }
            }
        }
                state.problem?.let { Problem(it) }
        // Only while the form is open, as on the web: folded away, it is just the link.
        state.result?.takeIf { state.isOpen }?.let { result ->
            Text(countSentence(result), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
            if (result is CountResult.Adjusted) {
                TextButton(onClick = viewModel::undo, enabled = !state.isUndoing) { Text(if (state.isUndoing) "Taking it back" else "Undo") }
            }
        }
    }
}
