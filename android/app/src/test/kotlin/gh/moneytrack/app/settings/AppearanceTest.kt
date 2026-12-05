package gh.moneytrack.app.settings

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class AppearanceTest {
    /** A preferences file in memory. */
    private class MapStore(val values: MutableMap<String, String> = mutableMapOf()) : SettingStore {
        override fun read(key: String): String? = values[key]

        override fun write(key: String, value: String) {
            values[key] = value
        }

        override fun remove(key: String) {
            values.remove(key)
        }
    }

    @Test
    fun `auto follows the phone and the others ignore it`() {
        assertTrue(isDark(Appearance.AUTO, isPhoneDark = true))
        assertFalse(isDark(Appearance.AUTO, isPhoneDark = false))
        assertFalse(isDark(Appearance.LIGHT, isPhoneDark = true))
        assertTrue(isDark(Appearance.DARK, isPhoneDark = false))
    }

    @Test
    fun `nothing chosen yet is auto`() {
        assertEquals(Appearance.AUTO, AppearanceSetting(MapStore()).choice.value)
    }

    @Test
    fun `a choice shows at once and is still there next launch`() {
        val store = MapStore()
        val setting = AppearanceSetting(store)

        setting.choose(Appearance.DARK)

        assertEquals(Appearance.DARK, setting.choice.value)
        assertEquals(Appearance.DARK, AppearanceSetting(store).choice.value)
    }

    @Test
    fun `the stored spellings never change, so an older choice still reads`() {
        assertEquals(listOf("auto", "light", "dark"), Appearance.entries.map { it.stored })
        assertEquals(Appearance.LIGHT, AppearanceSetting(MapStore(mutableMapOf("appearance" to "light"))).choice.value)
    }

    @Test
    fun `a choice this build does not know reads as auto`() {
        assertEquals(Appearance.AUTO, AppearanceSetting(MapStore(mutableMapOf("appearance" to "sepia"))).choice.value)
    }
}
