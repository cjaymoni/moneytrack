package gh.moneytrack.app.accounts

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import uniffi.mt_ffi.AccountKind

class NewAccountTest {
    @Test
    fun `an empty opening is zero, and the currency is read whatever its case`() {
        val ready = assertIs<AccountCheck.Ready>(
            checkAccount(AccountFields(name = " Kɔkɔɔ savings ", kind = AccountKind.BANK, currency = "usd", opening = "")),
        )
        assertEquals(CheckedAccount("Kɔkɔɔ savings", AccountKind.BANK, "USD", 0), ready.account)
    }

    @Test
    fun `a card already owing opens below zero`() {
        val ready = assertIs<AccountCheck.Ready>(checkAccount(AccountFields(name = "Visa", opening = "-150")))
        assertEquals(-15_000, ready.account.openingMinorUnits)
    }

    @Test
    fun `a nameless account is refused`() {
        val refused = assertIs<AccountCheck.Refused>(checkAccount(AccountFields(name = "  ")))
        assertEquals(setOf(AccountField.NAME), refused.problems.keys)
    }

    @Test
    fun `a currency rust does not know is named as the currency, not the amount`() {
        val refused = assertIs<AccountCheck.Refused>(checkAccount(AccountFields(name = "Wallet", currency = "CEDI")))
        assertEquals(setOf(AccountField.CURRENCY), refused.problems.keys)
    }

    @Test
    fun `an opening with too many places is named`() {
        val refused = assertIs<AccountCheck.Refused>(checkAccount(AccountFields(name = "Wallet", opening = "10.555")))
        assertEquals("That has more decimal places than GHS uses.", refused.problems[AccountField.OPENING])
    }
}
