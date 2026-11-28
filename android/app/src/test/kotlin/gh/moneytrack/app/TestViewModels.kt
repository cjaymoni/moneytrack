package gh.moneytrack.app

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore

/**
 * Holds a test's ViewModels the way a screen's back-stack entry does, so [clear] ends them
 * as leaving the screen would: their scopes cancel and their subscriptions close, instead
 * of running on into the next test.
 */
class TestViewModels {
    private val store = ViewModelStore()
    private var made = 0

    /** Makes a ViewModel with [make] and keeps it until [clear]. */
    inline fun <reified T : ViewModel> keep(noinline make: () -> T): T = keep(T::class.java, make)

    @PublishedApi
    internal fun <T : ViewModel> keep(type: Class<T>, make: () -> T): T {
        val factory = object : ViewModelProvider.Factory {
            override fun <V : ViewModel> create(modelClass: Class<V>): V = modelClass.cast(make())!!
        }
        made += 1
        return ViewModelProvider(store, factory)["test-$made", type]
    }

    fun clear() = store.clear()
}
