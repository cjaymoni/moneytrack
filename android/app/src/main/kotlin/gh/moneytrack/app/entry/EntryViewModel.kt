package gh.moneytrack.app.entry

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.reported
import gh.moneytrack.core.Ledger
import java.time.Clock
import java.time.LocalDate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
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
    /** What the ladder proposes for what is typed so far, whether or not it is chosen. */
    val suggestion: CategorySuggestion? = null,
    /** Something about suggestions worth saying: rules skipped, or suggesting failed. */
    val suggestionNotice: String? = null,
    /** The account being added to, once read. Nothing can be saved before it is here. */
    val account: AccountDto? = null,
    /** The account could not be read; the screen says so instead of showing a form. */
    val accountFailure: String? = null,
    /** The account is not in the ledger any more, so there is nothing to add to. */
    val isAccountGone: Boolean = false,
) {
    /** The line above the chips, shown only while the chosen category is the suggested one. */
    val suggestionReason: String?
        get() = suggestion?.takeIf { it.categoryId == fields.categoryId }?.reason
}

/**
 * Records one row into the account [accountId].
 *
 * The account is read here rather than handed in, so the form does not depend on what
 * another screen happens to be showing: it survives that screen failing a read, and the
 * process being recreated with only the route to go on.
 */
class EntryViewModel(
    private val ledger: Ledger,
    private val accountId: String,
    private val clock: Clock = Clock.systemDefaultZone(),
) : ViewModel() {

    private val mutableState = today().let { day -> MutableStateFlow(EntryState(today = day, fields = EntryFields(date = day))) }
    val state: StateFlow<EntryState> = mutableState.asStateFlow()

    init {
        viewModelScope.launch { loadAccount() }
        viewModelScope.launch {
            try {
                val categories = ledger.categories()
                mutableState.update { it.copy(categories = categories) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableState.update {
                    it.copy(
                        categoryFailure = reported(
                            "Categories could not be read, so this entry will be saved without one.",
                            "read categories for an entry into account $accountId",
                            failure,
                        ),
                    )
                }
            }
        }
        viewModelScope.launch { suggestAsTyped() }
    }

    private suspend fun loadAccount() {
        try {
            val account = ledger.accounts().firstOrNull { it.id == accountId }
            mutableState.update { if (account == null) it.copy(isAccountGone = true) else it.copy(account = account) }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            mutableState.update {
                it.copy(
                    accountFailure = reported(
                        "This account could not be read, so nothing can be added to it. Close this and try again.",
                        "read account $accountId for a new entry",
                        failure,
                    ),
                )
            }
        }
    }

    /**
     * Asks the ladder about what is typed, once typing pauses, and lets the answer fill the
     * category unless the person has chosen one. A newer question cancels an older one in
     * flight, and an answer that lands after the words have moved on is dropped.
     */
    @OptIn(FlowPreview::class, ExperimentalCoroutinesApi::class)
    private suspend fun suggestAsTyped() {
        mutableState
            .map { it.fields.suggestionQuery to it.categories }
            .distinctUntilChanged()
            .debounce(SUGGEST_AFTER_MILLIS)
            .mapLatest { (query, categories) -> query to lookUp(query, categories) }
            .collect { (query, looked) ->
                mutableState.update { state ->
                    if (state.fields.suggestionQuery != query) return@update state
                    state.copy(
                        fields = state.fields.suggested(looked.suggestion),
                        suggestion = looked.suggestion,
                        suggestionNotice = looked.notice,
                    )
                }
            }
    }

    /** What one question to the ladder came back with. */
    private data class Looked(val suggestion: CategorySuggestion?, val notice: String?)

    private suspend fun lookUp(query: SuggestionQuery?, categories: List<CategoryDto>): Looked {
        if (query == null || categories.isEmpty()) return Looked(null, null)
        return try {
            val verdict = ledger.suggestCategory(query.label, query.counterparty, query.direction)
            Looked(suggestionFrom(verdict, categories.associateBy { it.id }), skippedRulesNotice(verdict))
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            // The entry is still whole without a suggestion, so this is said, not raised.
            Looked(
                null,
                reported(
                    "No category could be suggested this time. Pick one, or save without.",
                    "suggest a category in account $accountId",
                    failure,
                ),
            )
        }
    }

    fun setDirection(direction: Direction) = edit { directed(direction) }

    /** The person pressed a chip: files the entry under [categoryId], or under none. */
    fun setCategory(categoryId: String?) = edit(EntryField.LABEL) { filedByHand(categoryId) }

    fun setAmount(amount: String) = edit(EntryField.AMOUNT) { copy(amount = amount) }

    fun setLabel(label: String) = edit(EntryField.LABEL) { copy(label = label) }

    fun setCounterparty(counterparty: String) = edit { copy(counterparty = counterparty) }

    fun setDate(day: LocalDate) = edit { dated(day, today()) }

    fun setExpected(isExpected: Boolean) = edit { copy(isExpected = isExpected) }

    /**
     * Checks the form and, if it passes, writes the row. Ignored while a write is running,
     * and before the account has been read: the screen offers no Save until it has.
     */
    fun save() {
        val today = today()
        val current = mutableState.updateAndGet { it.copy(today = today, fields = it.fields.asOf(today)) }
        val account = current.account ?: return
        if (current.isSaving || current.isSaved) return

        val categoryName = current.categories.firstOrNull { it.id == current.fields.categoryId }?.name
        when (val check = checkEntry(current.fields, account.currency, categoryName, clock.instant(), clock.zone)) {
            is EntryCheck.Refused -> mutableState.update { it.copy(problems = check.problems) }
            is EntryCheck.Ready -> write(account, check.entry)
        }
    }

    private fun write(account: AccountDto, entry: CheckedEntry) {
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
                    it.copy(
                        isSaving = false,
                        saveFailure = reported(
                            "This entry was not saved. What you typed is still here; try again.",
                            "record an entry into account ${account.id}",
                            failure,
                        ),
                    )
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

    private companion object {
        /** How long typing has to pause before the ladder is asked: a beat, not a wait. */
        const val SUGGEST_AFTER_MILLIS = 300L
    }

    private fun today(): LocalDate = clock.instant().atZone(clock.zone).toLocalDate()
}
