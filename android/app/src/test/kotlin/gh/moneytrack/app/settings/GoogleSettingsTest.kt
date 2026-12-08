package gh.moneytrack.app.settings

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** Reading the Google settings a build was made with. */
class GoogleSettingsTest {
    @Test
    fun filledSettingsRead() {
        val settings = GoogleSettings.of(" 123-abc.apps.googleusercontent.com ", "123", "picker-key")

        assertEquals(GoogleSettings("123-abc.apps.googleusercontent.com", "123", "picker-key"), settings)
    }

    @Test
    fun aBuildWithoutAnEnvFileHasNoSettings() {
        assertNull(GoogleSettings.of("", "", ""))
        assertNull(GoogleSettings.of("123-abc.apps.googleusercontent.com", "123", "  "))
        assertNull(GoogleSettings.of("", "123", "picker-key"))
    }
}
