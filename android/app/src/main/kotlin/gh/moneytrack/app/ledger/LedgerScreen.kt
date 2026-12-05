package gh.moneytrack.app.ledger

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import gh.moneytrack.app.R
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.CategoryChips
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.inkButton
import gh.moneytrack.app.ui.kindFor
import gh.moneytrack.app.ui.kindName
import gh.moneytrack.app.ui.ordered
import uniffi.mt_ffi.AccountDto
import uniffi.mt_ffi.CategoryDto

/**
 * The ledger: what an account holds, then one list running through a ruled TODAY line into
 * the rows still expected. History and outlook are the same list.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LedgerScreen(
    state: LedgerState,
    onChooseAccount: (String) -> Unit,
    onNewAccount: () -> Unit,
    onNewEntry: (AccountDto) -> Unit,
    onRefile: (transactionId: String, categoryId: String?) -> Unit,
    onMarkHappened: (transactionId: String) -> Unit,
    notice: String?,
    onNoticeShown: () -> Unit,
    onRetry: () -> Unit,
    countIt: @Composable (account: AccountDto, view: LedgerView) -> Unit = { _, _ -> },
    onSettings: () -> Unit = {},
    onSort: () -> Unit = {},
    onImport: () -> Unit = {},
    onInbox: () -> Unit = {},
) {
    val showing = state as? LedgerState.Showing
    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(notice) {
        if (notice != null) {
            snackbar.showSnackbar(notice)
            onNoticeShown()
        }
    }
    Scaffold(
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = {
            TopAppBar(
                title = { Text("Ledger") },
                actions = {
                    if (showing != null) {
                        AccountPicker(showing.accounts, showing.account, onChooseAccount, onNewAccount)
                    }
                    MoreMenu(onSort, onImport, onInbox, onSettings)
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
        floatingActionButton = {
            if (showing != null) {
                FloatingActionButton(onClick = { onNewEntry(showing.account) }) {
                    Icon(painterResource(R.drawable.ic_add), contentDescription = "New entry")
                }
            }
        },
    ) { padding ->
        Column(Modifier.padding(padding).fillMaxSize()) {
            when (state) {
                LedgerState.Loading -> Unit
                LedgerState.NoAccounts -> FirstAccount(onNewAccount)
                is LedgerState.Failed -> Unreadable(state.reason, onRetry)
                is LedgerState.Showing -> Ledger(state.account, state.categories, state.view, onRefile, onMarkHappened) {
                    countIt(state.account, state.view)
                }
            }
        }
    }
}

/** The account switcher: the open account's name, and a menu of the others. */
@Composable
private fun AccountPicker(
    accounts: List<AccountDto>,
    open: AccountDto,
    onChoose: (String) -> Unit,
    onNewAccount: () -> Unit,
) {
    var isOpen by remember { mutableStateOf(false) }
    TextButton(onClick = { isOpen = true }) {
        Text(
            open.name,
            style = MaterialTheme.typography.labelLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.semantics { contentDescription = "Account: ${open.name}. Change account" },
        )
        Icon(painterResource(R.drawable.ic_expand_more), contentDescription = null)
    }
    DropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }) {
        accounts.forEach { account ->
            DropdownMenuItem(
                text = { Text("${account.name} · ${kindName(account.kind)} · ${account.currency}") },
                onClick = {
                    isOpen = false
                    onChoose(account.id)
                },
            )
        }
        HorizontalDivider()
        DropdownMenuItem(
            text = { Text("Open another account") },
            onClick = {
                isOpen = false
                onNewAccount()
            },
        )
    }
}

@Composable
private fun Ledger(
    account: AccountDto,
    categories: List<CategoryDto>,
    view: LedgerView,
    onRefile: (transactionId: String, categoryId: String?) -> Unit,
    onMarkHappened: (transactionId: String) -> Unit,
    countIt: @Composable () -> Unit,
) {
    val palette = MoneytrackTheme.palette
    var refiling: LedgerRow? by remember { mutableStateOf(null) }
    refiling?.let { row ->
        RefileSheet(row, categories, onDismiss = { refiling = null }) { categoryId ->
            refiling = null
            if (categoryId != row.categoryId) onRefile(row.id, categoryId)
        }
    }
    Column(Modifier.padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4)) {
        Row(verticalAlignment = Alignment.Bottom) {
            Text(
                view.currency,
                style = MaterialTheme.typography.labelLarge,
                color = palette.inkSecondary,
                modifier = Modifier.padding(end = Spacing.C2, bottom = Spacing.C1),
            )
            Text(
                view.balance,
                style = MaterialTheme.typography.displaySmall,
                modifier = Modifier.semantics { heading() },
            )
        }
        Spacer(Modifier.padding(top = Spacing.C2))
        Text(
            "${account.name} · ${kindName(account.kind)} · ${view.asOf}",
            style = MaterialTheme.typography.labelLarge,
            color = palette.inkSecondary,
        )
        countIt()
    }
    HorizontalDivider(color = palette.ruleStrong)

    if (view.isEmpty) {
        Message(
            title = "Nothing recorded yet.",
            body = "Starting balance ${view.opening} ${view.currency}. Entries you add show here, " +
                "each with the balance after it.",
        )
        return
    }

    val listState = rememberLazyListState()
    // Open on the most recent rows rather than on the day the account was opened: the TODAY
    // rule lands a few rows up from the bottom, with the forecast just below it.
    LaunchedEffect(account.id) {
        listState.scrollToItem((view.past.size - RECENT_ROWS_ABOVE_TODAY).coerceAtLeast(0))
    }
    LazyColumn(
        state = listState,
        // Clears the floating action control so the last row is never under it.
        contentPadding = PaddingValues(bottom = 96.dp),
        modifier = Modifier.fillMaxSize(),
    ) {
        item(key = "opening") { Opening(view) }
        items(view.past, key = { it.id }) { row -> LedgerRowItem(row, onMarkHappened) { refiling = row } }
        item(key = "today") { TodayRule() }
        items(view.ahead, key = { it.id }) { row -> LedgerRowItem(row, onMarkHappened) { refiling = row } }
        if (view.beyond > 0) {
            item(key = "beyond") {
                val noun = if (view.beyond == 1) "entry" else "entries"
                Text(
                    "${view.beyond} more planned $noun after the next ${AHEAD.toDays()} days.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = palette.inkSecondary,
                    modifier = Modifier.padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
                )
            }
        }
    }
}

/** How many past rows show above the TODAY rule when the ledger opens. */
private const val RECENT_ROWS_ABOVE_TODAY = 8

@Composable
private fun Opening(view: LedgerView) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = Spacing.GUTTER, vertical = Spacing.C3),
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text("Starting balance", style = MaterialTheme.typography.labelSmall, color = MoneytrackTheme.palette.inkMuted)
        Text(view.opening, style = MaterialTheme.typography.labelLarge, color = MoneytrackTheme.palette.inkSecondary)
    }
    HorizontalDivider(color = MoneytrackTheme.palette.rule)
}

/** The ruled oxblood line between what has happened and what is expected. */
@Composable
private fun TodayRule() {
    val grade = MaterialTheme.colorScheme.primary
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = Spacing.GUTTER, vertical = Spacing.C2)
            .semantics(mergeDescendants = true) { heading() },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("Today", style = MaterialTheme.typography.labelSmall, color = grade)
        Spacer(Modifier.width(Spacing.C2))
        HorizontalDivider(color = grade, thickness = 1.5.dp)
    }
}

/**
 * One row: a date gutter, what it was and who with, and the amount over the balance after.
 * A planned row sets in future ink — a colour of its own, never a fade.
 */
@Composable
private fun LedgerRowItem(row: LedgerRow, onMarkHappened: (String) -> Unit, onOpen: () -> Unit) {
    val palette = MoneytrackTheme.palette
    val ink = if (row.isPlanned) palette.inkFuture else palette.ink
    val amountInk = if (row.isIncome && !row.isPlanned) palette.income else ink
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(onClickLabel = "Change category", onClick = onOpen)
            .padding(horizontal = Spacing.GUTTER, vertical = Spacing.C3)
            .semantics(mergeDescendants = true) {},
        horizontalArrangement = Arrangement.spacedBy(Spacing.C3),
    ) {
        Text(
            row.gutter,
            style = MaterialTheme.typography.bodySmall,
            color = palette.inkMuted,
            modifier = Modifier.width(46.dp).semantics { contentDescription = row.spokenDate },
        )
        Column(Modifier.weight(1f)) {
            Text(row.label, style = MaterialTheme.typography.titleSmall, color = ink)
            SubLine(row)
            if (row.isDue) {
                OutlinedButton(onClick = { onMarkHappened(row.id) }, modifier = Modifier.padding(top = Spacing.C2)) {
                    Text(if (row.isIncome) "Mark as received" else "Mark as paid")
                }
            }
        }
        Column(horizontalAlignment = Alignment.End) {
            Text(row.amount, style = MaterialTheme.typography.titleMedium, color = amountInk, textAlign = TextAlign.End)
            Text(
                row.balanceAfter,
                style = MaterialTheme.typography.bodySmall,
                color = if (row.isShort) MaterialTheme.colorScheme.primary else palette.inkSecondary,
                modifier = Modifier.semantics { contentDescription = "balance after ${row.balanceAfter}" },
            )
        }
    }
    HorizontalDivider(Modifier.padding(horizontal = Spacing.GUTTER), color = palette.rule)
}

/** Counterparty, category, whether it is planned, then how it got here. */
@Composable
private fun SubLine(row: LedgerRow) {
    val palette = MoneytrackTheme.palette
    val parts = buildList {
        row.counterparty?.let(::add)
        add(row.category ?: "No category")
        if (row.isRepeating) add("repeats")
        if (row.isPlanned) add("planned")
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (parts.isNotEmpty()) {
            Text(
                parts.joinToString(" · "),
                style = MaterialTheme.typography.bodySmall,
                color = palette.inkSecondary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
        }
        row.mark?.let { mark ->
            if (parts.isNotEmpty()) Spacer(Modifier.width(Spacing.C2))
            // The stamp proper — stencil face, oxblood edge, the press — arrives with the
            // review inbox, which is the only place a row can earn one on this device.
            Text(
                mark.text,
                style = MaterialTheme.typography.labelSmall,
                color = if (mark.isStamp) MaterialTheme.colorScheme.primary else palette.inkMuted,
            )
        }
    }
}

/**
 * Files one row somewhere else: the categories of its kind, with the current one chosen.
 * Pressing the chosen one again files it nowhere.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RefileSheet(
    row: LedgerRow,
    categories: List<CategoryDto>,
    onDismiss: () -> Unit,
    onChoose: (String?) -> Unit,
) {
    val byId = remember(categories) { categories.associateBy { it.id } }
    val ofKind = remember(categories, row.direction) { ordered(categories, kindFor(row.direction)) }
    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = MaterialTheme.colorScheme.surfaceContainer) {
        Column(
            Modifier.padding(start = Spacing.GUTTER, end = Spacing.GUTTER, bottom = Spacing.C8),
            verticalArrangement = Arrangement.spacedBy(Spacing.C3),
        ) {
            Text(
                "File \u201c${row.label}\u201d under",
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.semantics { heading() },
            )
            if (ofKind.isEmpty()) {
                Text(
                    "There are no categories for money ${if (row.isIncome) "in" else "out"} yet.",
                    style = MaterialTheme.typography.bodyLarge,
                )
            } else {
                CategoryChips(ofKind, byId, row.categoryId, onChoose)
            }
        }
    }
}

/** No account yet: the one thing to do is open one. */
@Composable
private fun FirstAccount(onNewAccount: () -> Unit) {
    Column(Modifier.padding(Spacing.GUTTER), verticalArrangement = Arrangement.spacedBy(Spacing.C4)) {
        Text("Start with one account.", style = MaterialTheme.typography.titleLarge)
        Text(
            "The wallet in your pocket, a MoMo number or a bank account. Each keeps its own balance " +
                "and its own currency. Everything stays on this phone.",
            style = MaterialTheme.typography.bodyLarge,
        )
        Button(
            onClick = onNewAccount,
            modifier = Modifier.fillMaxWidth(),
            colors = inkButton(),
        ) { Text("Open an account") }
    }
}

/** The places a ledger reaches that are not on the bar: importing, the inbox, sorting and Settings. */
@Composable
private fun MoreMenu(onSort: () -> Unit, onImport: () -> Unit, onInbox: () -> Unit, onSettings: () -> Unit) {
    var isOpen by remember { mutableStateOf(false) }
    IconButton(onClick = { isOpen = true }) {
        Icon(painterResource(R.drawable.ic_more_vert), contentDescription = "More options")
    }
    DropdownMenu(expanded = isOpen, onDismissRequest = { isOpen = false }) {
        DropdownMenuItem(text = { Text("Import a statement") }, onClick = { isOpen = false; onImport() })
        DropdownMenuItem(text = { Text("Inbox") }, onClick = { isOpen = false; onInbox() })
        DropdownMenuItem(text = { Text("Sort into categories") }, onClick = { isOpen = false; onSort() })
        DropdownMenuItem(text = { Text("Settings") }, onClick = { isOpen = false; onSettings() })
    }
}

/** A failed read, and the way to try again without waiting for something to change. */
@Composable
private fun Unreadable(reason: String, onRetry: () -> Unit) {
    Column(Modifier.padding(Spacing.GUTTER), verticalArrangement = Arrangement.spacedBy(Spacing.C4)) {
        Text(reason, style = MaterialTheme.typography.bodyLarge)
        OutlinedButton(onClick = onRetry) { Text("Try again") }
    }
}

@Composable
private fun Message(title: String, body: String) {
    Column(Modifier.padding(Spacing.GUTTER), verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
        Text(title, style = MaterialTheme.typography.titleSmall)
        Text(body, style = MaterialTheme.typography.bodyLarge, color = MoneytrackTheme.palette.inkSecondary)
    }
}
