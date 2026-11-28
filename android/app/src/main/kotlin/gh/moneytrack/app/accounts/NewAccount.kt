package gh.moneytrack.app.accounts

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.ui.amountProblem
import gh.moneytrack.app.ui.reported
import gh.moneytrack.core.Ledger
import gh.moneytrack.core.parseMoney
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.AccountKind
import uniffi.mt_ffi.BridgeException

/** The currency a new account starts in: the product is built in and for Ghana first. */
const val HOME_CURRENCY = "GHS"

/** A field on the new-account form that can be refused. */
enum class AccountField { NAME, CURRENCY, OPENING }

/** What the person has typed so far. */
data class AccountFields(
    val name: String = "",
    val kind: AccountKind = AccountKind.MOMO,
    val currency: String = HOME_CURRENCY,
    /** What it holds today. Empty means zero; negative is a card or loan already owing. */
    val opening: String = "",
)

/** A checked account, ready to open. */
data class CheckedAccount(val name: String, val kind: AccountKind, val currency: String, val openingMinorUnits: Long)

/** The verdict on the form. */
sealed interface AccountCheck {
    data class Ready(val account: CheckedAccount) : AccountCheck
    data class Refused(val problems: Map<AccountField, String>) : AccountCheck
}

/** Checks the form, reading the currency and the opening figure in Rust. */
fun checkAccount(fields: AccountFields): AccountCheck {
    val problems = mutableMapOf<AccountField, String>()
    val name = fields.name.trim()
    if (name.isEmpty()) problems[AccountField.NAME] = "Give the account a name, like “MTN MoMo”."

    val currency = fields.currency.trim().uppercase(Locale.ROOT)
    val typed = fields.opening.trim().ifEmpty { "0" }
    val openingMinorUnits: Long? = try {
        parseMoney(typed, currency).minorUnits
    } catch (refusal: BridgeException.InvalidCurrency) {
        problems[AccountField.CURRENCY] = "Use a three-letter currency code, like GHS or USD."
        null
    } catch (refusal: BridgeException) {
        problems[AccountField.OPENING] = amountProblem(refusal, currency)
        null
    }

    if (problems.isNotEmpty() || openingMinorUnits == null) return AccountCheck.Refused(problems)
    return AccountCheck.Ready(CheckedAccount(name, fields.kind, currency, openingMinorUnits))
}

/** The new-account screen's state. */
data class NewAccountState(
    val fields: AccountFields = AccountFields(),
    val problems: Map<AccountField, String> = emptyMap(),
    val isSaving: Boolean = false,
    val saveFailure: String? = null,
    /** Set once the account is written: the screen hands it back to the ledger. */
    val opened: AccountDto? = null,
)

/** Opens one account. */
class NewAccountViewModel(private val ledger: Ledger) : ViewModel() {
    private val mutableState = MutableStateFlow(NewAccountState())
    val state: StateFlow<NewAccountState> = mutableState.asStateFlow()

    fun setName(name: String) = edit(AccountField.NAME) { copy(name = name) }

    fun setKind(kind: AccountKind) = edit(null) { copy(kind = kind) }

    fun setCurrency(currency: String) = edit(AccountField.CURRENCY) { copy(currency = currency) }

    fun setOpening(opening: String) = edit(AccountField.OPENING) { copy(opening = opening) }

    /** Checks the form and, if it passes, opens the account. Ignored while a write is running. */
    fun save() {
        val current = mutableState.value
        if (current.isSaving || current.opened != null) return
        when (val check = checkAccount(current.fields)) {
            is AccountCheck.Refused -> mutableState.update { it.copy(problems = check.problems) }
            is AccountCheck.Ready -> open(check.account)
        }
    }

    private fun open(account: CheckedAccount) {
        mutableState.update { it.copy(problems = emptyMap(), isSaving = true, saveFailure = null) }
        viewModelScope.launch {
            try {
                val opened = ledger.openAccount(
                    name = account.name,
                    kind = account.kind,
                    currency = account.currency,
                    openingMinorUnits = account.openingMinorUnits,
                )
                mutableState.update { it.copy(isSaving = false, opened = opened) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableState.update {
                    it.copy(
                        isSaving = false,
                        saveFailure = reported(
                            "The account was not opened. What you typed is still here; try again.",
                            "open a ${account.kind} account in ${account.currency}",
                            failure,
                        ),
                    )
                }
            }
        }
    }

    private fun edit(field: AccountField?, change: AccountFields.() -> AccountFields) =
        mutableState.update { state ->
            state.copy(
                fields = state.fields.change(),
                problems = if (field == null) state.problems else state.problems - field,
                saveFailure = null,
            )
        }
}
