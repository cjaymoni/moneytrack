// The screens. Everything it shows, it asks `:core` for.

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

/**
 * The Google sign-in and Picker settings from the repository's `.env`
 * (`docs/google-setup.md`): plain `KEY=value` lines and blank lines, nothing else, because
 * Xcode reads the same file as build settings and would trip on what Gradle let through. A
 * missing file or key gives an empty value, so a checkout without one still builds and the
 * app says sharing is not set up.
 */
val googleSettings: Map<String, String> = rootDir.parentFile.resolve(".env").let { file ->
    if (!file.isFile) return@let emptyMap()
    file.readLines()
        .map(String::trim)
        .filter(String::isNotEmpty)
        .onEach { line ->
            require(!line.startsWith("#") && !line.startsWith("//") && line.contains('=')) {
                "${file.path}: every line must be KEY=value, with no comments, for Xcode to read it too"
            }
        }
        .associate { it.substringBefore('=').trim() to it.substringAfter('=').trim() }
}

/** `value` as a Java string literal for BuildConfig. */
fun javaString(value: String): String =
    "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

android {
    namespace = "gh.moneytrack.app"
    compileSdk = 37

    defaultConfig {
        applicationId = "gh.moneytrack.app"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        for (key in listOf("GOOGLE_PROJECT_NUMBER", "GOOGLE_ANDROID_CLIENT_ID", "GOOGLE_PICKER_API_KEY")) {
            buildConfigField("String", key, javaString(googleSettings[key].orEmpty()))
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    sourceSets["main"].kotlin.srcDirs("src/main/kotlin")
    // The Google Picker page both apps bundle, used where it lives rather than copied, so the
    // two cannot drift apart. It lands in assets as `picker.html`.
    sourceSets["main"].assets.srcDirs("src/main/assets", rootDir.parentFile.resolve("shared/google-picker"))
    sourceSets["test"].kotlin.srcDirs("src/test/kotlin")
    sourceSets["androidTest"].kotlin.srcDirs("src/androidTest/kotlin")
}

dependencies {
    implementation(project(":core"))

    val composeBom = platform("androidx.compose:compose-bom:2026.09.00")
    implementation(composeBom)
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")

    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.11.0")
    // Scopes each screen's ViewModel to its place on the back stack, so a closed entry
    // screen takes its half-typed form with it rather than handing it to the next one.
    implementation("androidx.navigation:navigation-compose:2.10.2")

    // The shared ledger: Google's sign-in for the drive.file scope, its code scanner (Play
    // services owns the camera, so the app asks for no camera permission), and the QR code an
    // invitation is shown as. `-play-services` awaits Google's tasks from coroutines.
    implementation("com.google.android.gms:play-services-auth:22.0.0")
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    implementation("com.google.zxing:core:3.5.4")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-play-services:1.11.0")
    // The Picker's web view takes its answer through a message listener tied to the page's
    // origin, which needs androidx.webkit on every supported Android version.
    implementation("androidx.webkit:webkit:1.18.0")

    // The screens' logic is tested on the JVM against the real Rust, like `:core`'s: the
    // desktop JNA finds the library this laptop built (see the root build file).
    testImplementation("org.jetbrains.kotlin:kotlin-test-junit:2.4.21")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.11.0")
    testImplementation("net.java.dev.jna:jna:5.19.1")
    // Android's org.json is a stub on the JVM; the real one, for reading the Picker's answer.
    testImplementation("org.json:json:20260814")

    // On-device tests, for what needs real Android: navigation's back stack. Run with
    // `./gradlew connectedDebugAndroidTest` against an emulator or a phone.
    androidTestImplementation(composeBom)
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
    androidTestImplementation("androidx.navigation:navigation-testing:2.10.2")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test:runner:1.7.0")
    // Compose's test rule idles through Espresso; the version it brings by default calls an
    // InputManager method newer Android removed, so it is pinned to one that does not.
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
    androidTestImplementation("org.jetbrains.kotlin:kotlin-test-junit:2.4.21")
}
