package gh.moneytrack.app.ledger

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Button
import androidx.compose.material3.TextButton
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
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
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.util.lerp
import gh.moneytrack.app.R
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Figure
import gh.moneytrack.app.ui.LightStatusIcons
import gh.moneytrack.app.ui.PRINT_MILLIS
import gh.moneytrack.app.ui.Seal
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.TEXT_X
import gh.moneytrack.app.ui.WEAVE_MILLIS
import gh.moneytrack.app.ui.WaveBand
import gh.moneytrack.app.ui.engravedField
import gh.moneytrack.app.ui.rosette
import gh.moneytrack.app.ui.noteButton
import gh.moneytrack.app.ui.kindName
import gh.moneytrack.app.ui.securityThread
import uniffi.mt_ffi.AccountDto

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
    onEditEntry: (accountId: String, transactionId: String) -> Unit,
    onUndoCorrection: (transactionId: String) -> Unit,
    onMarkHappened: (transactionId: String) -> Unit,
    onSettleMove: (transferId: String) -> Unit,
    onDeleteMove: (transferId: String) -> Unit,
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
    LightStatusIcons()
    Scaffold(
        snackbarHost = { SnackbarHost(snackbar) },
        topBar = {
            Field(showing) {
                TopAppBar(
                    title = { Text("Ledger") },
                    actions = {
                        if (showing != null) {
                            AccountPicker(showing.accounts, showing.account, onChooseAccount, onNewAccount)
                        }
                        MoreMenu(onSort, onImport, onInbox, onSettings)
                    },
                    colors = TopAppBarDefaults.topAppBarColors(
                        containerColor = Color.Transparent,
                        titleContentColor = MoneytrackTheme.palette.onNote,
                        actionIconContentColor = MoneytrackTheme.palette.onNote,
                    ),
                )
            }
        },
        floatingActionButton = {
            if (showing != null) NewEntryButton { onNewEntry(showing.account) }
        },
    ) { padding ->
        Column(Modifier.padding(padding).fillMaxSize()) {
            when (state) {
                LedgerState.Loading -> Unit
                LedgerState.NoAccounts -> FirstAccount(onNewAccount)
                is LedgerState.Failed -> Unreadable(state.reason, onRetry)
                is LedgerState.Showing -> Ledger(
                    state,
                    onEdit = { row -> onEditEntry(state.account.id, row.id) },
                    onUndoCorrection = onUndoCorrection,
                    actions = MoveActions(onMarkHappened, onSettleMove, onDeleteMove),
                ) {
                    countIt(state.account, state.view)
                }
            }
        }
    }
}

/**
 * The engraved field across the top: the bar, then what the open account holds in Bodoni,
 * then the wave band that closes it. A rosette sits in the corner, under the iris.
 */
@Composable
private fun Field(showing: LedgerState.Showing?, bar: @Composable () -> Unit) {
    val palette = MoneytrackTheme.palette
    Box(Modifier.fillMaxWidth().clipToBounds().engravedField().rosette(diameter = 290.dp, overhang = 96.dp, drop = 44.dp)) {
        Column {
            bar()
            if (showing != null) {
                Column(Modifier.padding(start = Spacing.GUTTER, end = Spacing.GUTTER, top = Spacing.C1, bottom = Spacing.C3)) {
                    Figure(
                        figure = showing.view.balance,
                        currency = showing.view.currency,
                        style = MaterialTheme.typography.displaySmall,
                        color = palette.onNote,
                        currencyColor = palette.onNote2,
                        modifier = Modifier.semantics(mergeDescendants = true) { heading() },
                    )
                    Text(
                        "${kindName(showing.account.kind)} · as of ${showing.view.asOf}",
                        style = MaterialTheme.typography.bodyMedium,
                        color = palette.onNote2,
                        modifier = Modifier.padding(top = Spacing.C2),
                    )
                }
            }
            WaveBand(Modifier.fillMaxWidth().height(22.dp))
        }
    }
}

/** The one primary action on the ledger, with a short stripe of thread down its left. */
@Composable
private fun NewEntryButton(onClick: () -> Unit) {
    val goldHi = MoneytrackTheme.palette.goldHi
    FloatingActionButton(onClick = onClick, modifier = Modifier.size(64.dp)) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Canvas(Modifier.fillMaxSize().clearAndSetSemantics {}) {
                val left = 14.dp.toPx()
                val width = 4.dp.toPx()
                var top = 0f
                while (top < size.height) {
                    drawRect(goldHi, Offset(left, top), Size(width, 6.dp.toPx()), alpha = 0.85f)
                    top += 10.dp.toPx()
                }
            }
            Icon(painterResource(R.drawable.ic_add), contentDescription = "New entry", modifier = Modifier.size(28.dp))
        }
    }
}

/** The account chip's outline, as a share of the field's text colour. */
private const val CHIP_STROKE = 0.45f

/** The account switcher: the open account's name, and a menu of the others. */
@Composable
private fun AccountPicker(
    accounts: List<AccountDto>,
    open: AccountDto,
    onChoose: (String) -> Unit,
    onNewAccount: () -> Unit,
) {
    var isOpen by remember { mutableStateOf(false) }
    val onNote = MoneytrackTheme.palette.onNote
    // The reference's chip: a pill outlined in 45% of the field's text, on the field.
    OutlinedButton(
        onClick = { isOpen = true },
        colors = ButtonDefaults.outlinedButtonColors(contentColor = onNote),
        border = BorderStroke(1.dp, onNote.copy(alpha = CHIP_STROKE)),
        contentPadding = PaddingValues(start = 14.dp, end = Spacing.C3),
        modifier = Modifier.heightIn(min = 40.dp),
    ) {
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
    showing: LedgerState.Showing,
    onEdit: (LedgerRow) -> Unit,
    onUndoCorrection: (transactionId: String) -> Unit,
    actions: MoveActions,
    countIt: @Composable () -> Unit,
) {
    val (_, account, _, view, weaving) = showing
    // Ids, not rows, so an open sheet or dialog survives rotation and comes back over the row
    // as it now reads; a row gone meanwhile simply closes it.
    var movingId: String? by rememberSaveable { mutableStateOf(null) }
    var correctingId: String? by rememberSaveable { mutableStateOf(null) }
    val rowsById = remember(view) { (view.past + view.ahead).associateBy { it.id } }
    movingId?.let(rowsById::get)?.let { row -> MoveSheet(row, actions, onDismiss = { movingId = null }) }
    correctingId?.let(rowsById::get)?.let { row ->
        UndoCorrectionDialog(row, onDismiss = { correctingId = null }) {
            correctingId = null
            onUndoCorrection(row.id)
        }
    }
    Column(Modifier.padding(horizontal = Spacing.GUTTER)) { countIt() }

    if (view.isEmpty) {
        Message(
            title = "Nothing recorded yet.",
            body = "Starting balance ${view.opening} ${view.currency}. Entries you add show here, " +
                "each with the balance after it.",
        )
        return
    }

    val lines = remember(view) { ledgerLines(view) }
    val listState = rememberLazyListState()
    // Open on the most recent rows rather than on the day the account was opened: the TODAY
    // rule lands a few rows up from the bottom, with the forecast just below it.
    LaunchedEffect(account.id) {
        val today = lines.indexOf(LedgerLine.Today)
        listState.scrollToItem((today - RECENT_LINES_ABOVE_TODAY).coerceAtLeast(0))
    }
    LazyColumn(
        state = listState,
        // Clears the floating action control so the last row is never under it.
        contentPadding = PaddingValues(bottom = 104.dp),
        modifier = Modifier.fillMaxSize(),
    ) {
        items(lines, key = { it.key }) { line ->
            when (line) {
                LedgerLine.Opening -> Opening(view)
                is LedgerLine.DayHead -> DayHead(line)
                is LedgerLine.Entry -> LedgerRowItem(line.row, isWeaving = line.row.id in weaving, onSettle = actions::settle) {
                    when (opening(line.row)) {
                        is RowOpening.Move -> movingId = line.row.id
                        RowOpening.Correction -> correctingId = line.row.id
                        RowOpening.Edit -> onEdit(line.row)
                    }
                }
                LedgerLine.Today -> TodayRule()
                is LedgerLine.Beyond -> {
                    val noun = if (line.count == 1) "entry" else "entries"
                    Text(
                        "${line.count} more planned $noun after the next ${AHEAD.toDays()} days.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MoneytrackTheme.palette.ink2,
                        modifier = Modifier.padding(start = TEXT_X, end = Spacing.GUTTER, top = Spacing.C4, bottom = Spacing.C4),
                    )
                }
            }
        }
    }
}

/** How many list lines (rows and day heads) show above the TODAY rule when the ledger opens. */
private const val RECENT_LINES_ABOVE_TODAY = 10

/** A ledger row's least height, so three facts fit a one-handed row. */
private val ROW_MIN_HEIGHT = 66.dp

@Composable
private fun Opening(view: LedgerView) {
    Row(
        Modifier.fillMaxWidth().padding(start = TEXT_X, end = Spacing.GUTTER, top = Spacing.C4, bottom = Spacing.C3),
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text("Starting balance", style = MaterialTheme.typography.bodySmall, color = MoneytrackTheme.palette.ink3)
        Text(view.opening, style = MaterialTheme.typography.bodySmall, color = MoneytrackTheme.palette.ink2)
    }
}

/** The head of one day's rows, on the same line row text starts on. */
@Composable
private fun DayHead(head: LedgerLine.DayHead) {
    Text(
        head.spokenDay,
        style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.ExtraBold),
        color = MoneytrackTheme.palette.ink,
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = TEXT_X, end = Spacing.GUTTER, top = Spacing.C5, bottom = Spacing.C1)
            .semantics { heading() },
    )
}

/** The double ink rule between what has happened and what is expected, with a seal at its end. */
@Composable
private fun TodayRule() {
    val palette = MoneytrackTheme.palette
    Row(
        Modifier
            .fillMaxWidth()
            .padding(start = 14.dp, end = Spacing.GUTTER, top = Spacing.C5, bottom = Spacing.C1)
            .semantics(mergeDescendants = true) { heading() },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        // Primary, not note: note green vanishes on the dark scheme's paper.
        Seal(24.dp, MaterialTheme.colorScheme.primary)
        Text("Today", style = MaterialTheme.typography.bodySmall.copy(fontWeight = FontWeight.ExtraBold), color = palette.ink)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            HorizontalDivider(color = palette.ink, thickness = 1.dp)
            HorizontalDivider(color = palette.ink, thickness = 1.dp)
        }
    }
}

/**
 * One row: what it was and who with, and the amount over the balance after, with its thread
 * down the lane on the left. A planned row sets in future ink, a colour of its own, never a
 * fade. A row just checked weaves its thread in, then prints its proof word.
 */
@Composable
private fun LedgerRowItem(row: LedgerRow, isWeaving: Boolean, onSettle: (LedgerRow) -> Unit, onOpen: () -> Unit) {
    val palette = MoneytrackTheme.palette
    val ink = if (row.isPlanned) palette.inkFuture else palette.ink
    val amountInk = if (row.isIncome && !row.isPlanned) palette.income else ink
    // Durations follow the system's animation scale, so "Remove animations" settles both at once.
    val woven = remember(row.id) { Animatable(if (isWeaving) 0f else 1f) }
    val printed = remember(row.id) { Animatable(if (isWeaving) 0f else 1f) }
    LaunchedEffect(row.id) {
        if (woven.value < 1f) woven.animateTo(1f, tween(WEAVE_MILLIS, easing = LinearEasing))
        if (printed.value < 1f) printed.animateTo(1f, tween(PRINT_MILLIS, easing = SETTLE))
    }
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = ROW_MIN_HEIGHT)
            .securityThread(threadFor(row), palette) { woven.value }
            .clickable(onClickLabel = openLabel(row), onClick = onOpen)
            .padding(start = TEXT_X, end = Spacing.GUTTER, top = Spacing.C3, bottom = Spacing.C3)
            .semantics(mergeDescendants = true) {},
        horizontalArrangement = Arrangement.spacedBy(Spacing.C3),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(row.label, style = MaterialTheme.typography.titleSmall, color = ink)
            SubLine(row) { printed.value }
            if (row.isDue) {
                OutlinedButton(onClick = { onSettle(row) }, modifier = Modifier.padding(top = Spacing.C2)) {
                    Text(row.settleLabel)
                }
            }
        }
        Column(horizontalAlignment = Alignment.End) {
            Text(row.amount, style = MaterialTheme.typography.titleMedium, color = amountInk, textAlign = TextAlign.End)
            Text(
                row.balanceAfter,
                style = MaterialTheme.typography.bodySmall,
                color = if (row.isShort) palette.vermilion else palette.ink3,
                modifier = Modifier.semantics { contentDescription = "balance after ${row.balanceAfter}" },
            )
        }
    }
    HorizontalDivider(Modifier.padding(start = TEXT_X), color = palette.rule)
}

/** The reference's `--mt-ease`, cubic-bezier(.16, 1, .3, 1): quick out, long settle. */
private val SETTLE = CubicBezierEasing(0.16f, 1f, 0.3f, 1f)

/** The proof word's tracking as it prints, from loose to its resting 0.02em. */
private const val PRINT_TRACKING_FROM = 0.3f
private const val PRINT_TRACKING_TO = 0.02f

/** Counterparty, category, whether it is planned, then how it got here. */
@Composable
private fun SubLine(row: LedgerRow, printed: () -> Float) {
    val palette = MoneytrackTheme.palette
    val parts = buildList {
        row.counterparty?.let(::add)
        add(row.category ?: if (row.transferId != null) "Transfer between your accounts" else "No category")
        if (row.isRepeating) add("repeats")
        if (row.isPlanned) add("planned")
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        row.mark?.let { mark ->
            // The proof word leads: "Checked" in proof gold, anything by hand in quiet ink.
            val print = printed()
            Text(
                mark.text,
                style = MaterialTheme.typography.labelSmall.let { proof ->
                    if (mark.isStamp) {
                        proof.copy(letterSpacing = lerp(PRINT_TRACKING_FROM, PRINT_TRACKING_TO, print).em)
                    } else {
                        proof.copy(fontWeight = FontWeight.SemiBold, letterSpacing = 0.em)
                    }
                },
                color = if (mark.isStamp) palette.goldText else palette.ink3,
                modifier = Modifier.graphicsLayer { alpha = print },
            )
            Spacer(Modifier.width(Spacing.C2))
        }
        Text(
            parts.joinToString(" · "),
            style = MaterialTheme.typography.bodySmall,
            color = palette.ink3,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false),
        )
    }
}

/** What a tap on [row] does, said to a screen reader. */
private fun openLabel(row: LedgerRow): String = when (opening(row)) {
    is RowOpening.Move -> "Move options"
    RowOpening.Correction -> "Undo correction"
    RowOpening.Edit -> "Change or delete"
}

/**
 * A balance correction is not edited: its amount is whatever made the balance match the
 * count. It can be undone, and the account counted again.
 */
@Composable
private fun UndoCorrectionDialog(row: LedgerRow, onDismiss: () -> Unit, onUndo: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("${row.label}, ${row.amount}") },
        text = {
            Text("A correction makes the balance match what you counted. Undo it, then count again if the figure was wrong.")
        },
        confirmButton = {
            TextButton(onClick = onUndo) { Text("Undo correction", color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Keep it") } },
    )
}

/** What can be done to a planned row or a move, routed so a move always changes as a pair. */
private class MoveActions(
    private val onMarkHappened: (transactionId: String) -> Unit,
    val onSettleMove: (transferId: String) -> Unit,
    val onDeleteMove: (transferId: String) -> Unit,
) {
    /** Marks [row] as happened; a move settles both its sides. */
    fun settle(row: LedgerRow) {
        val transferId = row.transferId
        if (transferId != null) onSettleMove(transferId) else onMarkHappened(row.id)
    }
}

/**
 * A move's actions: mark a planned one as made, or delete it. Both change the two accounts
 * together, and deleting asks first, since nothing undoes it.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MoveSheet(row: LedgerRow, actions: MoveActions, onDismiss: () -> Unit) {
    val transferId = row.transferId ?: return
    var isConfirmingDelete by remember { mutableStateOf(false) }
    ModalBottomSheet(onDismissRequest = onDismiss, containerColor = MaterialTheme.colorScheme.surfaceContainer) {
        Column(
            Modifier.padding(start = Spacing.GUTTER, end = Spacing.GUTTER, bottom = Spacing.C8),
            verticalArrangement = Arrangement.spacedBy(Spacing.C3),
        ) {
            Text("${row.label}, ${row.amount}", style = MaterialTheme.typography.titleLarge, modifier = Modifier.semantics { heading() })
            Text(
                "A move between your own accounts changes both of them together.",
                style = MaterialTheme.typography.bodyLarge,
                color = MoneytrackTheme.palette.ink2,
            )
            if (row.isPlanned) {
                Button(
                    onClick = { actions.onSettleMove(transferId); onDismiss() },
                    colors = noteButton(),
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Mark as moved") }
            }
            OutlinedButton(
                onClick = { isConfirmingDelete = true },
                colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error),
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Delete move") }
        }
    }
    if (isConfirmingDelete) {
        AlertDialog(
            onDismissRequest = { isConfirmingDelete = false },
            title = { Text("Delete this move?") },
            text = { Text("It comes out of both accounts, and their balances change back.") },
            confirmButton = {
                TextButton(onClick = { isConfirmingDelete = false; actions.onDeleteMove(transferId); onDismiss() }) {
                    Text("Delete move", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { isConfirmingDelete = false }) { Text("Keep it") } },
        )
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
            colors = noteButton(),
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
        Text(body, style = MaterialTheme.typography.bodyLarge, color = MoneytrackTheme.palette.ink2)
    }
}
