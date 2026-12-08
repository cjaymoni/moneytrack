package gh.moneytrack.app.sharing

import gh.moneytrack.app.TestLedger
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlinx.coroutines.runBlocking
import uniffi.mt_ffi.ShareException
import uniffi.mt_ffi.invitationPassphraseWords

/** The calls on a real ledger, as far as they go without Drive. */
class SharingCallsTest {
    private val phone = TestLedger()

    @AfterTest
    fun cleanUp() = phone.delete()

    @Test
    fun `a new ledger is in no shared ledger, and leaving one does nothing`() = runBlocking<Unit> {
        val calls = SharingCalls.on(phone.open())
        assertNull(calls.shared())
        calls.leave()
        assertNull(calls.shared())
    }

    @Test
    fun `there is no invitation to show outside a shared ledger`() = runBlocking<Unit> {
        val calls = SharingCalls.on(phone.open())
        assertFailsWith<ShareException.NotShared> { calls.invitationCode() }
        assertFailsWith<ShareException.NotShared> { calls.sealInvitation() }
    }

    @Test
    fun `a code that is not an invitation is refused`() = runBlocking<Unit> {
        val calls = SharingCalls.on(phone.open())
        assertFailsWith<ShareException.NotInvitation> { calls.join("https://example.com") }
        assertNull(calls.shared())
    }

    @Test
    fun `bytes that are not a sealed invitation are refused before the words are weighed`() = runBlocking<Unit> {
        val calls = SharingCalls.on(phone.open())
        assertFailsWith<ShareException.NotInvitation> { calls.joinSealed(byteArrayOf(1, 2, 3), "apple banana") }
        assertNull(calls.shared())
    }

    @Test
    fun `a passphrase has the number of words the form counts towards`() {
        assertEquals(6u, invitationPassphraseWords())
    }
}
