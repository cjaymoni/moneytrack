package gh.moneytrack.app

import kotlinx.coroutines.DelicateCoroutinesApi
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.newSingleThreadContext
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.rules.TestWatcher
import org.junit.runner.Description

/**
 * Stands a real single thread in for Android's main thread.
 *
 * A real thread rather than a test dispatcher, because the store's calls finish on Rust's
 * own threads: virtual time cannot wait for them, and a ViewModel test that skips ahead of
 * the database is testing nothing.
 */
@OptIn(ExperimentalCoroutinesApi::class, DelicateCoroutinesApi::class)
class MainDispatcherRule : TestWatcher() {
    private val main = newSingleThreadContext("test-main")

    override fun starting(description: Description) = Dispatchers.setMain(main)

    override fun finished(description: Description) {
        Dispatchers.resetMain()
        main.close()
    }
}
