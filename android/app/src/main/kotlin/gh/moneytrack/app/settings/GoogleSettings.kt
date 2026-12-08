package gh.moneytrack.app.settings

import gh.moneytrack.app.BuildConfig

/**
 * The Google sign-in and Picker settings this build was made with, from the repository's
 * `.env` (`docs/google-setup.md`). None is secret: Google ties the Android client to this
 * package and its signing key, and the Picker key to the project.
 */
data class GoogleSettings(
    /** The Android OAuth client. */
    val clientId: String,
    /** The Cloud project's number, which the Picker takes as its app id. */
    val projectNumber: String,
    /** The key the Picker is opened with. */
    val pickerApiKey: String,
) {
    companion object {
        /** What this build holds, or null when it was made without them. */
        fun ofBuild(): GoogleSettings? = of(
            clientId = BuildConfig.GOOGLE_ANDROID_CLIENT_ID,
            projectNumber = BuildConfig.GOOGLE_PROJECT_NUMBER,
            pickerApiKey = BuildConfig.GOOGLE_PICKER_API_KEY,
        )

        /**
         * The settings, or null when any is blank, as in a build without a `.env`, so the
         * app says sharing is not set up rather than send Google an empty client.
         */
        fun of(clientId: String, projectNumber: String, pickerApiKey: String): GoogleSettings? {
            val values = listOf(clientId, projectNumber, pickerApiKey).map(String::trim)
            if (values.any(String::isEmpty)) return null
            return GoogleSettings(values[0], values[1], values[2])
        }
    }
}
