package gh.moneytrack.app.settings

import android.content.SharedPreferences
import androidx.core.content.edit
import gh.moneytrack.app.ui.logFailure
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Light or dark: following the phone, or fixed. */
enum class Appearance(
    /** How it is written down: never renamed, so an older choice still reads. */
    val stored: String,
    val label: String,
) {
    AUTO("auto", "Auto"),
    LIGHT("light", "Light"),
    DARK("dark", "Dark"),
}

/** Whether to paint dark, given the choice and what the phone is set to. */
fun isDark(appearance: Appearance, isPhoneDark: Boolean): Boolean = when (appearance) {
    Appearance.AUTO -> isPhoneDark
    Appearance.LIGHT -> false
    Appearance.DARK -> true
}

/** Somewhere small to keep a setting: the phone's preferences, or a map in a test. */
interface SettingStore {
    fun read(key: String): String?

    fun write(key: String, value: String)

    fun remove(key: String)
}

/** The phone's own preferences file, private to the app. */
class PreferencesStore(private val preferences: SharedPreferences) : SettingStore {
    override fun read(key: String): String? = preferences.getString(key, null)

    // apply, not commit: written in the background, and read back from memory meanwhile.
    override fun write(key: String, value: String) = preferences.edit { putString(key, value) }

    override fun remove(key: String) = preferences.edit { remove(key) }
}

/**
 * The appearance chosen in Settings, kept across launches. Auto until someone chooses.
 *
 * A stored value this build does not know — written by a newer one — reads as Auto, and is
 * logged so it can be found; the screen still opens either way.
 */
class AppearanceSetting(private val store: SettingStore) {
    private val mutableChoice = MutableStateFlow(readChoice())
    val choice: StateFlow<Appearance> = mutableChoice.asStateFlow()

    fun choose(appearance: Appearance) {
        store.write(KEY, appearance.stored)
        mutableChoice.value = appearance
    }

    private fun readChoice(): Appearance {
        val stored = store.read(KEY) ?: return Appearance.AUTO
        return Appearance.entries.firstOrNull { it.stored == stored } ?: Appearance.AUTO.also {
            logFailure("read the appearance setting", IllegalStateException("unknown appearance “$stored”; using auto"))
        }
    }

    private companion object {
        const val KEY = "appearance"
    }
}
