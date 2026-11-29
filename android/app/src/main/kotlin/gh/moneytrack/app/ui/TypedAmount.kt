package gh.moneytrack.app.ui

import gh.moneytrack.core.parseMoney
import uniffi.mt_ffi.BridgeException

/** An amount a person typed, read in Rust: the minor units, or what to fix. */
sealed interface TypedAmount {
    data class Read(val minorUnits: Long) : TypedAmount

    data class Refused(val problem: String) : TypedAmount
}

/**
 * Reads what was typed as an amount of [currency]. Rust decides what the digits mean and how
 * many places the currency has; this says, in plain words, what to fix. Whether nothing, or
 * a negative, is acceptable is the caller's to judge — each form says it differently.
 */
fun typedAmount(typed: String, currency: String): TypedAmount {
    val text = typed.trim()
    if (text.isEmpty()) return TypedAmount.Refused("Enter an amount.")
    return try {
        TypedAmount.Read(parseMoney(text, currency).minorUnits)
    } catch (refusal: BridgeException) {
        TypedAmount.Refused(amountProblem(refusal, currency))
    }
}
