package gh.moneytrack.app.categories

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import gh.moneytrack.app.insights.Report
import gh.moneytrack.app.insights.failedReport
import gh.moneytrack.app.ui.LiveRead
import gh.moneytrack.app.ui.refusalOr
import gh.moneytrack.core.Ledger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.CategoryKind
import uniffi.mt_ffi.ChangedTable

/** The add form, as typed. */
data class CategoryForm(
    val kind: CategoryKind = CategoryKind.EXPENSE,
    val name: String = "",
    /** Null means its own heading. */
    val parentId: String? = null,
    val problem: String? = null,
    val isSaving: Boolean = false,
)

/** A category being renamed, in place on its row. */
data class Renaming(val categoryId: String, val name: String, val problem: String? = null, val isSaving: Boolean = false)

/** A category being deleted, in place on its row, and where its rows go. */
data class Deleting(val categoryId: String, val moveTo: String? = null, val problem: String? = null, val isSaving: Boolean = false)

/** The category list: adding, renaming and deleting. */
class CategoriesViewModel(
    private val ledger: Ledger,
    reading: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val live = LiveRead(
        viewModelScope, ledger, setOf(ChangedTable.CATEGORIES), flowOf(Unit), Report.Loading, reading,
        read = { Report.Ready(ledger.categories()) },
        unreadable = failedReport<Unit>("the categories"),
    )
    val report: StateFlow<Report<List<CategoryDto>>> = live.state

    private val mutableForm = MutableStateFlow(CategoryForm())
    val form: StateFlow<CategoryForm> = mutableForm.asStateFlow()

    private val mutableRenaming = MutableStateFlow<Renaming?>(null)
    val renaming: StateFlow<Renaming?> = mutableRenaming.asStateFlow()

    private val mutableDeleting = MutableStateFlow<Deleting?>(null)
    val deleting: StateFlow<Deleting?> = mutableDeleting.asStateFlow()

    /** A change of side means a different list of parents, so the chosen one goes. */
    fun setKind(kind: CategoryKind) = mutableForm.update { if (it.kind == kind) it else it.copy(kind = kind, parentId = null, problem = null) }
    fun setName(name: String) = mutableForm.update { it.copy(name = name, problem = null) }
    fun setParent(parentId: String?) = mutableForm.update { it.copy(parentId = parentId, problem = null) }

    /** Adds the category in the form; the form stays open for another. */
    fun add() {
        val current = mutableForm.value
        if (current.isSaving) return
        if (current.name.isBlank()) return mutableForm.update { it.copy(problem = "Give it a name, like “Trotro”.") }
        mutableForm.update { it.copy(isSaving = true, problem = null) }
        viewModelScope.launch {
            try {
                ledger.createCategory(current.name.trim(), current.kind, current.parentId)
                mutableForm.update { it.copy(name = "", parentId = null, isSaving = false) }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                mutableForm.update { it.copy(isSaving = false, problem = refusalOr(failure, "The category was not added. Try again.", "add a ${current.kind} category")) }
            }
        }
    }

    fun startRenaming(category: CategoryDto) {
        mutableDeleting.value = null
        mutableRenaming.value = Renaming(category.id, category.name)
    }
    fun setNewName(name: String) = mutableRenaming.update { it?.copy(name = name, problem = null) }
    fun cancelRenaming() {
        mutableRenaming.value = null
    }

    fun saveRename() {
        val open = mutableRenaming.value ?: return
        if (open.isSaving) return
        if (open.name.isBlank()) return mutableRenaming.update { it?.copy(problem = "Give it a name.") }
        mutableRenaming.update { it?.copy(isSaving = true, problem = null) }
        viewModelScope.launch {
            try {
                                ledger.renameCategory(open.categoryId, open.name.trim())
                // Only the form this save came from: the person may have moved on to another.
                mutableRenaming.update { if (it?.categoryId == open.categoryId) null else it }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                                val problem = refusalOr(failure, "The category was not renamed. Try again.", "rename category ${open.categoryId}")
                mutableRenaming.update { if (it?.categoryId == open.categoryId) it.copy(isSaving = false, problem = problem) else it }
            }
        }
    }

    /** Opens the delete question on [category], or closes it if it is already open there. */
    fun toggleDeleting(category: CategoryDto) {
        mutableRenaming.value = null
        mutableDeleting.update { if (it?.categoryId == category.id) null else Deleting(category.id) }
    }
    fun setMoveTo(categoryId: String?) = mutableDeleting.update { it?.copy(moveTo = categoryId, problem = null) }

    fun delete() {
        val open = mutableDeleting.value ?: return
        if (open.isSaving) return
        mutableDeleting.update { it?.copy(isSaving = true, problem = null) }
        viewModelScope.launch {
            try {
                                ledger.deleteCategory(open.categoryId, open.moveTo)
                mutableDeleting.update { if (it?.categoryId == open.categoryId) null else it }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                                val problem = refusalOr(failure, "The category was not deleted. Try again.", "delete category ${open.categoryId}")
                mutableDeleting.update { if (it?.categoryId == open.categoryId) it.copy(isSaving = false, problem = problem) else it }
            }
        }
    }

    fun retry() = live.retry()
}
