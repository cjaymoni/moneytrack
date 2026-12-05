package gh.moneytrack.app.ui

import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SavingTest {
    @Test
    fun `a file never written to is removed only when known to be empty`() {
        assertTrue(isSafeToRemoveUnwritten(0L))
        // A file the person picked to overwrite still holds what it held.
        assertFalse(isSafeToRemoveUnwritten(48_213L))
        // A provider that will not say is trusted with nothing.
        assertFalse(isSafeToRemoveUnwritten(null))
    }
}
