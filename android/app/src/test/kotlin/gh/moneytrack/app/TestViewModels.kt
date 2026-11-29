package gh.moneytrack.app

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

/**
 * Holds a test's ViewModels the way a screen's back-stack entry does, so [clear] ends them
 * as leaving the screen would: their scopes cancel and their subscriptions close, instead
 * of running on into the next test.
 *
 * Clear before the main-dispatcher rule finishes: [clear] waits for the cancelled work to
 * wind down, and that work finishes on the stand-in main thread.
 */
class TestViewModels {
    private val store = ViewModelStore()
    private var made = 0
    private val jobs = mutableListOf<Job>()

    /** Makes a ViewModel with [make] and keeps it until [clear]. */
    inline fun <reified T : ViewModel> keep(noinline make: () -> T): T = keep(T::class.java, make)

    @PublishedApi
    internal fun <T : ViewModel> keep(type: Class<T>, make: () -> T): T {
        val factory = object : ViewModelProvider.Factory {
            override fun <V : ViewModel> create(modelClass: Class<V>): V = modelClass.cast(make())!!
        }
        made += 1
        return ViewModelProvider(store, factory)["test-$made", type].also { jobs += it.viewModelScope.coroutineContext.job }
    }

    /** Clears every ViewModel and waits until the work they had running has ended. */
    fun clear() {
        store.clear()
        runBlocking { withTimeout(WIND_DOWN_MILLIS) { jobs.forEach { it.join() } } }
    }

    private companion object {
        /** Ample for a cancelled read to notice; a test that hangs here has a real leak. */
        const val WIND_DOWN_MILLIS = 5_000L
    }
}
