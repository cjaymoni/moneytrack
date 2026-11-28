// Plugin versions live here and nowhere else, so the two modules cannot drift apart.
//
// There is no `kotlin.android` plugin: AGP 9 compiles Kotlin itself, and declaring the old
// plugin beside it is an error rather than a duplicate.
plugins {
    id("com.android.application") version "9.5.1" apply false
    id("com.android.library") version "9.5.1" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21" apply false
}

// Both modules' unit tests load the library through JNA, out of the workspace's own target
// directory. Which directory depends on the JDK: Gradle's test worker is whatever JVM is
// installed, and an x86_64 JDK running under Rosetta on an Apple silicon Mac needs an
// x86_64 library. `tools/android-libs.sh` builds the matching one; both candidates are on
// the path so neither arrangement needs a flag.
subprojects {
    tasks.withType<Test>().configureEach {
        val isMac = System.getProperty("os.name").startsWith("Mac")
        val target = when (System.getProperty("os.arch")) {
            "aarch64" -> if (isMac) "aarch64-apple-darwin" else "aarch64-unknown-linux-gnu"
            "x86_64", "amd64" -> if (isMac) "x86_64-apple-darwin" else "x86_64-unknown-linux-gnu"
            else -> null
        }
        val candidates = listOfNotNull(target?.let { "../target/$it/debug" }, "../target/debug")
        systemProperty(
            "jna.library.path",
            candidates.joinToString(File.pathSeparator) {
                rootProject.layout.projectDirectory.dir(it).asFile.absolutePath
            }
        )
    }
}
