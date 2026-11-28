package gh.moneytrack.app.entry

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.core.Ledger
import java.time.Clock
import java.time.LocalDate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.Direction

/** The entry screen: what is typed, what is wrong with it, and whether it has been written. */
data class EntryState(
    /** The reader's today, which the date line and a "planned" default are read against. */
    val today: LocalDate,
    val fields: EntryFields,
    val problems: Map<EntryField, String> = emptyMap(),
    val isSaving: Boolean = false,
    /** The write failed; the form is kept as it was so nothing has to be typed again. */
    val saveFailure: String? = null,
    val isSaved: Boolean = false,
    /** Every category; the screen shows the kind that matches the direction. */
    val categories: List<CategoryDto> = emptyList(),
    /** The categories could not be read; the entry can still be saved without one. */
    val categoryFailure: String? = null,
)

/** Records one row into [account]. */
class EntryViewModel(
    private val ledger: Ledger,
    val account: AccountDto,
    private val clock: Clock = Clock.systemDefaultZone(),
) : ViewModel() {

    private val mutableState = today().let { day -> MutableStateFlow(EntryState(today = day, fields = EntryFields(date = day))) }
    val state: StateFlow<EntryState> = mutableState.asStateFlow()

    init {
        viewModelScope.launch {
            try {
                val categories = ledger.categories()
                mutableState.update { it.copy(categories = categories) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableState.update {
                    it.copy(categoryFailure = "Categories could not be read, so this entry will have none. ${failure.message}")
                }
            }
        }
    }

    fun setDirection(direction: Direction) = edit { directed(direction) }

    /** Files the entry under [categoryId], or under none. */
    fun setCategory(categoryId: String?) = edit(EntryField.LABEL) { copy(categoryId = categoryId) }

    fun setAmount(amount: String) = edit(EntryField.AMOUNT) { copy(amount = amount) }

    fun setLabel(label: String) = edit(EntryField.LABEL) { copy(label = label) }

    fun setCounterparty(counterparty: String) = edit { copy(counterparty = counterparty) }

    fun setDate(day: LocalDate) = edit { dated(day, today()) }

    fun setExpected(isExpected: Boolean) = edit { copy(isExpected = isExpected) }

    /** Checks the form and, if it passes, writes the row. Ignored while a write is running. */
    fun save() {
        val current = mutableState.value
        if (current.isSaving || current.isSaved) return

        val categoryName = current.categories.firstOrNull { it.id == current.fields.categoryId }?.name
        when (val check = checkEntry(current.fields, account.currency, categoryName, clock.instant(), clock.zone)) {
            is EntryCheck.Refused -> mutableState.update { it.copy(problems = check.problems) }
            is EntryCheck.Ready -> write(check.entry)
        }
    }

    private fun write(entry: CheckedEntry) {
        mutableState.update { it.copy(problems = emptyMap(), isSaving = true, saveFailure = null) }
        viewModelScope.launch {
            try {
                ledger.record(
                    accountId = account.id,
                    direction = entry.direction,
                    minorUnits = entry.minorUnits,
                    currency = account.currency,
                    label = entry.label,
                    bookedAt = entry.bookedAt,
                    status = entry.status,
                    counterparty = entry.counterparty,
                    categoryId = entry.categoryId,
                )
                mutableState.update { it.copy(isSaving = false, isSaved = true) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableState.update {
                    it.copy(isSaving = false, saveFailure = "This entry was not saved. ${failure.message}")
                }
            }
        }
    }

    /** Applies a change, clearing the refusal on the field it touched. */
    private fun edit(field: EntryField? = null, change: EntryFields.() -> EntryFields) =
        mutableState.update { state ->
            state.copy(
                fields = state.fields.change(),
                problems = if (field == null) state.problems else state.problems - field,
                saveFailure = null,
            )
        }

    private fun today(): LocalDate = clock.instant().atZone(clock.zone).toLocalDate()
}
