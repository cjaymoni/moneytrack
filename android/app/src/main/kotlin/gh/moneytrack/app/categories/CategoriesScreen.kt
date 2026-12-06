package gh.moneytrack.app.categories

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.insights.Choice
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.ReportOr
import gh.moneytrack.app.insights.SectionHeading
import gh.moneytrack.app.plans.Picker
import gh.moneytrack.app.plans.Problem
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.fullName
import gh.moneytrack.app.ui.noteButton
import gh.moneytrack.app.ui.ordered
import uniffi.mt_ffi.CategoryDto
import uniffi.mt_ffi.CategoryKind

private fun sideName(kind: CategoryKind): String = if (kind == CategoryKind.EXPENSE) "Spending" else "Income"

/** The categories: add one, rename one, delete one and say where its rows go. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CategoriesScreen(viewModel: CategoriesViewModel, onBack: () -> Unit) {
    val report by viewModel.report.collectAsStateWithLifecycle()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Categories") },
                navigationIcon = {
                    IconButton(onClick = onBack) { Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Back") }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C5),
        ) {
            Help("What each transaction was for. A category can have others inside it — Transport, with Trotro inside.")
            ReportOr(report, viewModel::retry) { categories ->
                var isAdding by rememberSaveable { mutableStateOf(false) }
                if (isAdding) {
                    AddForm(viewModel, categories, onDone = { isAdding = false })
                } else {
                    Button(onClick = { isAdding = true }, colors = noteButton(), modifier = Modifier.fillMaxWidth()) { Text("Add a category") }
                }
                listOf(CategoryKind.EXPENSE, CategoryKind.INCOME).forEach { kind -> Side(viewModel, categories, kind) }
            }
        }
    }
}

@Composable
private fun AddForm(viewModel: CategoriesViewModel, categories: List<CategoryDto>, onDone: () -> Unit) {
    val form by viewModel.form.collectAsStateWithLifecycle()
    val roots = categories.filter { it.kind == form.kind && it.parentId == null }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C3), modifier = Modifier.semantics { contentDescription = "Add a category" }) {
        Choice(listOf(CategoryKind.EXPENSE, CategoryKind.INCOME), form.kind, label = ::sideName, onChoose = viewModel::setKind)
        OutlinedTextField(
            value = form.name,
            onValueChange = { if (it.length <= NAME_CHARS) viewModel.setName(it) },
            label = { Text("Name") },
            placeholder = { Text(if (form.kind == CategoryKind.EXPENSE) "Trotro" else "Side hustle") },
            singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            modifier = Modifier.fillMaxWidth(),
        )
        Picker(
            label = "Under",
            options = listOf<String?>(null) + roots.map { it.id },
            chosen = form.parentId,
            name = { id -> roots.firstOrNull { it.id == id }?.name ?: "Nothing — its own heading" },
            onChoose = viewModel::setParent,
            modifier = Modifier.fillMaxWidth(),
        )
        form.problem?.let { Problem(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
            TextButton(onClick = onDone) { Text("Done") }
            Button(
                onClick = viewModel::add,
                enabled = !form.isSaving,
                colors = noteButton(),
                modifier = Modifier.weight(1f),
            ) { Text(if (form.isSaving) "Adding" else "Add") }
        }
    }
}

@Composable
private fun Side(viewModel: CategoriesViewModel, categories: List<CategoryDto>, kind: CategoryKind) {
    val rows = ordered(categories, kind)
    Column {
        SectionHeading(sideName(kind), Modifier.padding(bottom = Spacing.C2))
        HorizontalDivider(color = MoneytrackTheme.palette.ruleStrong)
        rows.forEach { category ->
            CategoryRow(viewModel, category, categories)
            HorizontalDivider(color = MoneytrackTheme.palette.rule)
        }
    }
}

@Composable
private fun CategoryRow(viewModel: CategoriesViewModel, category: CategoryDto, categories: List<CategoryDto>) {
    val renaming by viewModel.renaming.collectAsStateWithLifecycle()
    val deleting by viewModel.deleting.collectAsStateWithLifecycle()
    val isChild = category.parentId != null
    Column(Modifier.padding(start = if (isChild) Spacing.C6 else Spacing.C1, top = Spacing.C1, bottom = Spacing.C1)) {
        val rename = renaming?.takeIf { it.categoryId == category.id }
        if (rename != null) {
            RenameForm(viewModel, rename, category.name)
            return@Column
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(category.name, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
            TextButton(onClick = { viewModel.startRenaming(category) }, modifier = Modifier.semantics { contentDescription = "Rename ${category.name}" }) { Text("Rename") }
            TextButton(onClick = { viewModel.toggleDeleting(category) }, modifier = Modifier.semantics { contentDescription = "Delete ${category.name}" }) {
                Text("Delete", color = MoneytrackTheme.palette.vermilion)
            }
        }
        deleting?.takeIf { it.categoryId == category.id }?.let { DeleteForm(viewModel, it, category, categories) }
    }
}

@Composable
private fun RenameForm(viewModel: CategoriesViewModel, rename: Renaming, oldName: String) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2), modifier = Modifier.semantics { contentDescription = "Rename $oldName" }) {
        OutlinedTextField(
            value = rename.name,
            onValueChange = { if (it.length <= NAME_CHARS) viewModel.setNewName(it) },
            label = { Text("New name for $oldName") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        rename.problem?.let { Problem(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
            TextButton(onClick = viewModel::cancelRenaming) { Text("Cancel") }
            Button(onClick = viewModel::saveRename, enabled = !rename.isSaving, colors = noteButton()) { Text(if (rename.isSaving) "Saving" else "Save") }
        }
    }
}

@Composable
private fun DeleteForm(viewModel: CategoriesViewModel, deleting: Deleting, category: CategoryDto, categories: List<CategoryDto>) {
    val byId = categories.associateBy { it.id }
    val targets = ordered(categories, category.kind).filter { it.id != category.id }
    Column(Modifier.padding(vertical = Spacing.C2), verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        Picker(
            label = "Move its transactions to",
            options = listOf<String?>(null) + targets.map { it.id },
            chosen = deleting.moveTo,
            name = { id -> id?.let { byId[it] }?.let { target -> fullName(target, byId) } ?: "No category" },
            onChoose = viewModel::setMoveTo,
            modifier = Modifier.fillMaxWidth(),
        )
                Help(
            if (deleting.moveTo == null) {
                "Its regular payments will have no category, and its saved payee rules are removed. This can't be undone."
            } else {
                "Its regular payments and saved payee rules move the same way. This can't be undone."
            },
        )
        deleting.problem?.let { Problem(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.TARGET_GAP)) {
            TextButton(onClick = { viewModel.toggleDeleting(category) }) { Text("Keep it") }
            OutlinedButton(onClick = viewModel::delete, enabled = !deleting.isSaving) {
                Text(if (deleting.isSaving) "Deleting" else "Delete ${category.name}", color = MoneytrackTheme.palette.vermilion)
            }
        }
    }
}

/** The longest a category's name may be, as the schema allows. */
private const val NAME_CHARS = 64
