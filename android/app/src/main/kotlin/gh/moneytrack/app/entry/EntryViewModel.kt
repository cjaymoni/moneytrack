package gh.moneytrack.app.entry

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.fullName
import gh.moneytrack.app.ui.logNote
import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.app.ui.reported
import gh.moneytrack.core.Ledger
import java.time.Clock
import java.time.Instant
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
import uniffi.mt_ffi.StoreException
import uniffi.mt_ffi.TransactionDto
import uniffi.mt_ffi.TxSource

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
    /** Where a move can go: the other live accounts in the same currency, since a move never converts. */
    val moveTargets: List<AccountDto> = emptyList(),
    /** The id of the row being changed; null for a new entry. */
    val editingId: String? = null,
    /** The row being changed, once read. */
    val editing: TransactionDto? = null,
    /** The row asked to be changed is not in the ledger any more, or is not in this account. */
    val isRowGone: Boolean = false,
    /** The row asked to be changed is a move or a balance correction, which change elsewhere. */
    val isRowElsewhere: Boolean = false,
) {
    /** Changing a row already written, rather than adding one. */
    val isEditing: Boolean get() = editingId != null

    /** The form can be drawn: the account is read, and so is the row when one is being changed. */
    val isReady: Boolean get() = account != null && (editingId == null || editing != null)

    /**
     * Why the chosen chip is chosen, while only a suggestion chose it. Once the person picks a
     * chip, or opens a row that is already filed, the category is theirs and this is null.
     */
    val suggestionReason: String?
        get() = suggestion?.takeIf { !fields.isCategoryByHand && it.categoryId == fields.categoryId }?.reason

    /**
     * The line above the chips: why a suggestion chose the category, or else where the entry
     * is filed. Null with no category, so nothing stands above an empty choice.
     */
    val categoryLine: String?
        get() {
            suggestionReason?.let { return it }
            val byId = categories.associateBy { it.id }
            val chosen = fields.categoryId?.let(byId::get) ?: return null
            return "Filed under ${fullName(chosen, byId)}"
        }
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
    /** The row to change, or null to add a new one. It must be in [accountId]. */
    private val editingId: String? = null,
) : ViewModel() {

    private val mutableState = today().let { day ->
        MutableStateFlow(EntryState(today = day, fields = EntryFields(date = day), editingId = editingId))
    }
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
            val accounts = ledger.accounts()
            val account = accounts.firstOrNull { it.id == accountId }
            // The row is read with the account, so the form never shows blank and then jumps.
            val row = if (account == null) null else editingId?.let { readRow(it) }
            mutableState.update {
                when {
                    account == null -> it.copy(isAccountGone = true)
                    editingId != null && row == null -> it.copy(isRowGone = true)
                    row != null && !isEditable(row) -> it.copy(isRowElsewhere = true)
                    row != null -> it.copy(account = account, editing = row, fields = entryFields(row, clock.zone))
                    else -> it.copy(account = account, moveTargets = moveTargets(account, accounts))
                }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            mutableState.update {
                it.copy(
                    accountFailure = reported(
                        "This account could not be read, so nothing can be added to it. Close this and try again.",
                        "read account $accountId for ${editingId?.let { "changing row $it" } ?: "a new entry"}",
                        failure,
                    ),
                )
            }
        }
    }

    /**
     * The row to change, or null when it is gone, was never there, or is in another account
     * than the one this screen was opened on. Any other failure propagates.
     */
    private suspend fun readRow(id: String): TransactionDto? = try {
        ledger.transaction(id).takeIf { it.accountId == accountId }
    } catch (gone: StoreException.NotFound) {
        null
    } catch (malformed: StoreException.Value) {
        // A route carrying an id that is not one reads as a row that is not there.
        null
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

    fun setDirection(direction: Direction) = edit(EntryField.LABEL) { directed(direction) }

    /** Makes this a move to another account, to the first one offered unless one was picked. */
    fun setMove() {
        val first = state.value.moveTargets.firstOrNull()?.id
        edit(EntryField.LABEL) { moving(first) }
    }

    /** The person picked where the move goes. */
    fun setToAccount(toAccountId: String) = edit(EntryField.TO_ACCOUNT) { copy(toAccountId = toAccountId) }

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
        val toAccountName = current.moveTargets.firstOrNull { it.id == current.fields.toAccountId }?.name
        when (val check = checkEntry(current.fields, account.currency, categoryName, clock.instant(), clock.zone, toAccountName)) {
            is EntryCheck.Refused -> mutableState.update { it.copy(problems = check.problems) }
            is EntryCheck.Ready -> write(account, check.entry)
        }
    }

    private fun write(account: AccountDto, entry: CheckedEntry) {
        mutableState.update { it.copy(problems = emptyMap(), isSaving = true, saveFailure = null) }
        val editing = mutableState.value.editing
        viewModelScope.launch {
            try {
                val toAccountId = entry.toAccountId
                if (editing != null) {
                    ledger.editTransaction(
                        transactionId = editing.id,
                        direction = entry.direction,
                        minorUnits = entry.minorUnits,
                        currency = account.currency,
                        label = entry.label,
                        bookedAt = editedMoment(Instant.parse(editing.bookedAt), entry.bookedAt, clock.zone),
                        status = entry.status,
                        counterparty = entry.counterparty,
                        categoryId = entry.categoryId,
                        note = editing.note,
                        expectedUpdatedAt = editing.sync.updatedAt,
                    )
                } else if (toAccountId != null) {
                    ledger.recordTransfer(
                        fromAccountId = account.id,
                        toAccountId = toAccountId,
                        minorUnits = entry.minorUnits,
                        currency = account.currency,
                        label = entry.label,
                        bookedAt = entry.bookedAt,
                        status = entry.status,
                    )
                } else {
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
                }
                mutableState.update { it.copy(isSaving = false, isSaved = true) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (changed: StoreException.Conflict) {
                if (editing != null) {
                    takeChangedRow(editing.id, changed)
                } else {
                    mutableState.update {
                        it.copy(
                            isSaving = false,
                            saveFailure = refusalOr(
                                changed,
                                "This entry was not saved. What you typed is still here; try again.",
                                "record an entry from account ${account.id}",
                            ),
                        )
                    }
                }
            } catch (failure: Exception) {
                mutableState.update {
                    it.copy(
                        isSaving = false,
                        saveFailure = if (editing != null) {
                            entryRefusal(
                                failure,
                                "Your changes were not saved. What you typed is still here; try again.",
                                "change row ${editing.id} in account ${account.id}",
                            )
                        } else {
                            refusalOr(
                                failure,
                                "This entry was not saved. What you typed is still here; try again.",
                                "record an entry from account ${account.id}${entry.toAccountId?.let { " to $it" }.orEmpty()}",
                            )
                        },
                    )
                }
            }
        }
    }

    /**
     * The row [id] changed while it was open ([conflict]). What was typed stays, and the
     * screen takes the row as it now stands, so saving again is made over what is there,
     * knowingly. If it cannot be read again, says why instead.
     */
    private suspend fun takeChangedRow(id: String, conflict: StoreException.Conflict) {
        // logNote takes no ids, by its own rule; the reason is the store's, not typed text.
        logNote("change a row", "it changed while open: ${conflict.reason}")
        val current = try {
            readRow(id)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            mutableState.update {
                it.copy(
                    isSaving = false,
                    saveFailure = reported(
                        "This entry changed while it was open and could not be read again. Close this and open it again.",
                        "read row $id again after it changed while open",
                        failure,
                    ),
                )
            }
            return
        }
        mutableState.update {
            if (current == null) {
                it.copy(isSaving = false, saveFailure = ENTRY_GONE)
            } else {
                it.copy(isSaving = false, editing = current, saveFailure = ENTRY_CHANGED)
            }
        }
    }

    /**
     * Deletes the row being changed, after the screen has asked. Ignored for a new entry and
     * while a write is running; the screen closes once it is gone.
     */
    fun delete() {
        val current = mutableState.value
        val editing = current.editing ?: return
        if (current.isSaving || current.isSaved) return
        mutableState.update { it.copy(isSaving = true, saveFailure = null) }
        viewModelScope.launch {
            try {
                ledger.deleteTransaction(editing.id)
                mutableState.update { it.copy(isSaving = false, isSaved = true) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableState.update {
                    it.copy(
                        isSaving = false,
                        saveFailure = entryRefusal(
                            failure,
                            "That entry was not deleted. Try again.",
                            "delete row ${editing.id} in account $accountId",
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

/**
 * Whether the entry screen can change [row]. A move changes as a pair and a correction is
 * undone, so neither opens here; the ledger routes them elsewhere.
 */
internal fun isEditable(row: TransactionDto): Boolean =
    row.transferId == null && row.source != TxSource.ADJUSTMENT && row.counted == null

/** The accounts a move from [from] can go to: the others still open, in its currency. */
internal fun moveTargets(from: AccountDto, accounts: List<AccountDto>): List<AccountDto> =
    accounts.filter { it.id != from.id && it.currency == from.currency && it.archivedAt == null }
