package gh.moneytrack.app.categories

import gh.moneytrack.app.MainDispatcherRule
import gh.moneytrack.app.TestLedger
import gh.moneytrack.app.TestViewModels
import gh.moneytrack.app.insights.INSIGHTS_UNREADABLE
import gh.moneytrack.app.insights.Report
import java.time.LocalDate
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Rule
import uniffi.mt_ffi.BudgetPeriod
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.CategoryKind

class CategoriesViewModelTest {
    @get:Rule
    val main = MainDispatcherRule()
    private val testLedger = TestLedger()
    private val viewModels = TestViewModels()

    @AfterTest
    fun cleanUp() {
        viewModels.clear()
        testLedger.delete()
    }

    private suspend fun StateFlow<Report<List<CategoryDto>>>.ready(test: (List<CategoryDto>) -> Boolean = { true }) =
        withTimeout(5_000) { first { it is Report.Ready && test(it.value) } as Report.Ready }.value

    private suspend fun <T> StateFlow<T>.reaches(test: (T) -> Boolean): T = withTimeout(5_000) { first(test) }

    @Test
    fun `a category is added inside another, renamed, and deleted into a target`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val viewModel = viewModels.keep { CategoriesViewModel(ledger) }
        val transport = viewModel.report.ready().first { it.name == "Transport" }

        viewModel.setName("Trotro")
        viewModel.setParent(transport.id)
        viewModel.add()
        val trotro = viewModel.report.ready { list -> list.any { it.name == "Trotro" } }.first { it.name == "Trotro" }
        assertEquals(transport.id, trotro.parentId)
        assertEquals("", viewModel.form.value.name)

        viewModel.startRenaming(trotro)
        viewModel.setNewName("Tro-tro")
        viewModel.saveRename()
        viewModel.report.ready { list -> list.any { it.name == "Tro-tro" } }
        assertNull(viewModel.renaming.value)

        viewModel.toggleDeleting(trotro)
        viewModel.setMoveTo(transport.id)
        viewModel.delete()
        assertTrue(viewModel.report.ready { list -> list.none { it.id == trotro.id } }.none { it.id == trotro.id })
    }

    @Test
    fun `a category with a budget is kept, and the store says why`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val food = ledger.categories().first { it.name == "Food & groceries" }
        ledger.createBudget(food.id, BudgetPeriod.MONTHLY, 50_000, "GHS", 8_000, LocalDate.of(2026, 11, 20))
        val viewModel = viewModels.keep { CategoriesViewModel(ledger) }

        viewModel.toggleDeleting(food)
        viewModel.delete()

        val refused = viewModel.deleting.reaches { it?.problem != null }
        assertEquals("It has a budget; remove the budget first.", refused!!.problem)
    }

    @Test
    fun `a nameless category is refused in the form`() = runBlocking {
        val ledger = testLedger.open()
        val viewModel = viewModels.keep { CategoriesViewModel(ledger) }

        viewModel.setKind(CategoryKind.INCOME)
        viewModel.add()

        assertEquals("Give it a name, like “Trotro”.", viewModel.form.value.problem)
    }

    @Test
    fun `a blank new name is refused, and an add that fails says so`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val viewModel = viewModels.keep { CategoriesViewModel(ledger) }
        val transport = viewModel.report.ready().first { it.name == "Transport" }

        viewModel.startRenaming(transport)
        viewModel.setNewName("   ")
        viewModel.saveRename()
        assertEquals("Give it a name.", viewModel.renaming.value!!.problem)

        ledger.close()
        viewModel.setName("Trotro")
        viewModel.add()
        assertEquals("The category was not added. Try again.", viewModel.form.reaches { it.problem != null && !it.isSaving }.problem)
    }

    @Test
    fun `a refusal lands only on the row it came from`() = runBlocking {
        val ledger = testLedger.open()
        ledger.seedCategories()
        val food = ledger.categories().first { it.name == "Food & groceries" }
        ledger.createBudget(food.id, BudgetPeriod.MONTHLY, 50_000, "GHS", 8_000, LocalDate.of(2026, 11, 20))
        val viewModel = viewModels.keep { CategoriesViewModel(ledger) }
        val transport = viewModel.report.ready().first { it.name == "Transport" }

        viewModel.toggleDeleting(food)
        viewModel.delete()
        viewModel.toggleDeleting(transport)
        // Let the refused delete finish; it must not write onto Transport's question.
        kotlinx.coroutines.delay(300)

        assertEquals(transport.id, viewModel.deleting.value!!.categoryId)
        assertNull(viewModel.deleting.value!!.problem)
    }

    @Test
    fun `categories from a ledger that cannot be read say so`() = runBlocking {
        val ledger = testLedger.open()
        ledger.close()
        val viewModel = viewModels.keep { CategoriesViewModel(ledger) }

        assertEquals(Report.Failed(INSIGHTS_UNREADABLE), viewModel.report.reaches { it is Report.Failed })
    }
}
