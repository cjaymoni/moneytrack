package gh.moneytrack.app

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import gh.moneytrack.app.accounts.NewAccountScreen
import gh.moneytrack.app.accounts.NewAccountViewModel
import gh.moneytrack.app.categories.CategoriesScreen
import gh.moneytrack.app.categories.CategoriesViewModel
import gh.moneytrack.app.entry.EntryScreen
import gh.moneytrack.app.entry.EntryViewModel
import gh.moneytrack.app.imports.ImportScreen
import gh.moneytrack.app.imports.ImportViewModel
import gh.moneytrack.app.inbox.InboxScreen
import gh.moneytrack.app.inbox.InboxViewModel
import gh.moneytrack.app.insights.ForecastViewModel
import gh.moneytrack.app.insights.InsightsScreen
import gh.moneytrack.app.insights.SpendingViewModel
import gh.moneytrack.app.insights.TrendsViewModel
import gh.moneytrack.app.ledger.CountIt
import gh.moneytrack.app.ledger.CountItViewModel
import gh.moneytrack.app.ledger.LedgerScreen
import gh.moneytrack.app.ledger.LedgerState
import gh.moneytrack.app.ledger.LedgerViewModel
import gh.moneytrack.app.plans.BudgetsScreen
import gh.moneytrack.app.plans.BudgetsViewModel
import gh.moneytrack.app.plans.RecurringScreen
import gh.moneytrack.app.plans.RecurringViewModel
import gh.moneytrack.app.reports.PdfReportWriter
import gh.moneytrack.app.reports.REPORT_SCRATCH
import gh.moneytrack.app.reports.ReportViewModel
import gh.moneytrack.app.settings.AppearanceSetting
import gh.moneytrack.app.settings.BACKUP_SCRATCH
import gh.moneytrack.app.settings.BackupViewModel
import gh.moneytrack.app.settings.SettingStore
import gh.moneytrack.app.settings.SettingsScreen
import gh.moneytrack.app.settings.GoogleSettings
import gh.moneytrack.app.sharing.GoogleSignInHost
import gh.moneytrack.app.sharing.INVITATION_SCRATCH
import gh.moneytrack.app.sharing.PlayGoogleAccess
import gh.moneytrack.app.sharing.SharedLedgerScreen
import gh.moneytrack.app.sharing.SharedSyncHolder
import gh.moneytrack.app.sharing.SharingCalls
import gh.moneytrack.app.sharing.SharingRecords
import gh.moneytrack.app.sharing.SharingViewModel
import gh.moneytrack.app.sharing.SignInAgainBar
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.sorting.SortScreen
import gh.moneytrack.app.sorting.SortViewModel
import gh.moneytrack.core.Ledger
import java.time.LocalDate
import uniffi.mt_ffi.invitationPassphraseWords
import java.time.ZoneId

/** Where the app can be. Plain routes: none of them carries more than an id. */
internal object Route {
    const val LEDGER = "ledger"
    const val INSIGHTS = "insights"
    const val BUDGETS = "budgets"
    const val REPEATING = "repeating"
    const val NEW_ACCOUNT = "accounts/new"
    const val CATEGORIES = "categories"
    const val SORT = "sort"
    const val IMPORT = "import"
    const val INBOX = "inbox"
    const val SETTINGS = "settings"
    const val SHARED_LEDGER = "settings/shared-ledger"
    const val ACCOUNT_ID = "accountId"
    const val NEW_ENTRY = "entries/new/{$ACCOUNT_ID}"
    const val TRANSACTION_ID = "transactionId"
    const val EDIT_ENTRY = "entries/edit/{$ACCOUNT_ID}/{$TRANSACTION_ID}"

    fun newEntry(accountId: String) = "entries/new/$accountId"

    fun editEntry(accountId: String, transactionId: String) = "entries/edit/$accountId/$transactionId"
}

/**
 * The screens and the way between them. System Back is never intercepted: each screen
 * closes by popping, so the predictive back gesture shows where it is going.
 */
@Composable
fun AppNavigation(
    ledger: Ledger,
    appearance: AppearanceSetting,
    settings: SettingStore,
    google: PlayGoogleAccess?,
    onErase: suspend () -> Unit,
) {
    val navController = rememberNavController()
    // The ledger's ViewModel lives as long as the activity, so the account a person had
    // open is still open when they come back from adding to it.
    val ledgerViewModel: LedgerViewModel = viewModel(factory = viewModelFactory { initializer { LedgerViewModel(ledger) } })
    val ledgerState by ledgerViewModel.state.collectAsStateWithLifecycle()
    val notice by ledgerViewModel.notice.collectAsStateWithLifecycle()

    // The shared ledger's syncing lives as long as the activity, like the ledger's ViewModel:
    // it syncs whenever the app comes to the front and after changes, whatever is on screen.
    val googleSettings = remember { GoogleSettings.ofBuild() }
    val sharingRecords = remember(settings) { SharingRecords(settings) }
    val syncHolder: SharedSyncHolder = viewModel(factory = viewModelFactory { initializer { SharedSyncHolder(ledger, google, sharingRecords) } })
    val sync = syncHolder.sync
    google?.let { GoogleSignInHost(it) }
    LifecycleStartEffect(sync) {
        sync?.foregrounded()
        onStopOrDispose {}
    }
    val syncStatus = sync?.status?.collectAsStateWithLifecycle()?.value
    val needsSignIn = syncStatus?.needsSignIn == true

    val current by navController.currentBackStackEntryAsState()
    val place = current?.destination?.route
    Scaffold(
        bottomBar = {
            if (place in TOP_LEVEL.map { it.route }) {
                Column {
                    if (needsSignIn && sync != null) SignInAgainBar(onSignIn = { sync.syncNow() })
                    PlacesBar(place, onGo = navController::goTo)
                }
            }
        },
        // Each screen keeps its own Scaffold and insets; this one only adds the bar.
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
    ) { padding ->
        NavHost(navController, startDestination = Route.LEDGER, modifier = Modifier.padding(padding).consumeWindowInsets(padding)) {
            composable(Route.LEDGER) {
                LedgerScreen(
                    state = ledgerState,
                    onChooseAccount = ledgerViewModel::choose,
                    onNewAccount = { navController.navigate(Route.NEW_ACCOUNT) },
                    onNewEntry = { account -> navController.navigate(Route.newEntry(account.id)) },
                    onEditEntry = { accountId, transactionId -> navController.navigate(Route.editEntry(accountId, transactionId)) },
                    onUndoCorrection = ledgerViewModel::undoCorrection,
                    onMarkHappened = ledgerViewModel::markHappened,
                    onSettleMove = ledgerViewModel::settleMove,
                    onDeleteMove = ledgerViewModel::deleteMove,
                    notice = notice,
                    onNoticeShown = ledgerViewModel::noticeShown,
                    onRetry = ledgerViewModel::retry,
                    countIt = { account, view ->
                        // One per account, so switching accounts starts the count afresh.
                        val counting: CountItViewModel = viewModel(
                            key = "count-${account.id}",
                            factory = viewModelFactory { initializer { CountItViewModel(ledger, account.id, account.currency) } },
                        )
                        CountIt(counting, account.name, account.currency, view.balancePlain)
                    },
                    onSettings = { navController.navigate(Route.SETTINGS) },
                    onSort = { navController.navigate(Route.SORT) },
                    onImport = { navController.navigate(Route.IMPORT) },
                    onInbox = { navController.navigate(Route.INBOX) },
                )
            }
            composable(Route.INSIGHTS) {
                val spending: SpendingViewModel = viewModel(factory = viewModelFactory { initializer { SpendingViewModel(ledger) } })
                val trends: TrendsViewModel = viewModel(factory = viewModelFactory { initializer { TrendsViewModel(ledger) } })
                val forecast: ForecastViewModel = viewModel(factory = viewModelFactory { initializer { ForecastViewModel(ledger) } })
                val reportScratch = LocalContext.current.cacheDir.resolve(REPORT_SCRATCH)
                val reports: ReportViewModel = viewModel(
                    factory = viewModelFactory {
                        initializer {
                            val zone = ZoneId.systemDefault()
                            ReportViewModel(ledger, reportScratch, zone, PdfReportWriter { LocalDate.now(zone) })
                        }
                    },
                )
                InsightsScreen(spending, trends, forecast, reports)
            }
            composable(Route.BUDGETS) {
                val viewModel: BudgetsViewModel = viewModel(factory = viewModelFactory { initializer { BudgetsViewModel(ledger) } })
                BudgetsScreen(viewModel)
            }
            composable(Route.REPEATING) {
                val viewModel: RecurringViewModel = viewModel(factory = viewModelFactory { initializer { RecurringViewModel(ledger) } })
                RecurringScreen(viewModel)
            }
            composable(Route.SETTINGS) {
                val scratch = LocalContext.current.cacheDir.resolve(BACKUP_SCRATCH)
                val backups: BackupViewModel = viewModel(
                    factory = viewModelFactory { initializer { BackupViewModel(ledger, scratch, settings, ZoneId.systemDefault()) } },
                )
                SettingsScreen(
                    appearance,
                    backups,
                    onCategories = { navController.navigate(Route.CATEGORIES) },
                    onSharedLedger = { navController.navigate(Route.SHARED_LEDGER) },
                    isSyncRunning = syncStatus?.isRunning == true,
                    onErase = onErase,
                    onBack = { navController.backToLedger() },
                )
            }
            composable(Route.SHARED_LEDGER) {
                val scratch = LocalContext.current.cacheDir.resolve(INVITATION_SCRATCH)
                val viewModel: SharingViewModel = viewModel(
                    factory = viewModelFactory {
                        initializer {
                            SharingViewModel(SharingCalls.on(ledger), google, sync, sharingRecords, scratch, invitationPassphraseWords().toInt())
                        }
                    },
                )
                // Opened from Settings, so Back returns there.
                SharedLedgerScreen(viewModel, googleSettings, onBack = { navController.popBackStack(Route.SETTINGS, inclusive = false) })
            }
            composable(Route.CATEGORIES) {
                val viewModel: CategoriesViewModel = viewModel(factory = viewModelFactory { initializer { CategoriesViewModel(ledger) } })
                // Opened from Settings, so Back returns there.
                CategoriesScreen(viewModel, onBack = { navController.popBackStack(Route.SETTINGS, inclusive = false) })
            }
            composable(Route.SORT) {
                val viewModel: SortViewModel = viewModel(factory = viewModelFactory { initializer { SortViewModel(ledger) } })
                SortScreen(viewModel, onBack = { navController.backToLedger() })
            }
            composable(Route.IMPORT) {
                // Starts on the account the ledger is showing: the one most often meant.
                val shown = (ledgerState as? LedgerState.Showing)?.account?.id
                val viewModel: ImportViewModel = viewModel(factory = viewModelFactory { initializer { ImportViewModel(ledger, initialAccountId = shown) } })
                ImportScreen(
                    viewModel,
                    onBack = { navController.backToLedger() },
                    // In place of the import, so Back from the inbox goes to the ledger.
                    onReview = { navController.navigate(Route.INBOX) { popUpTo(Route.IMPORT) { inclusive = true } } },
                )
            }
            composable(Route.INBOX) {
                val viewModel: InboxViewModel = viewModel(factory = viewModelFactory { initializer { InboxViewModel(ledger) } })
                InboxScreen(viewModel, onBack = { navController.backToLedger() })
            }
            composable(Route.NEW_ACCOUNT) {
                val viewModel: NewAccountViewModel = viewModel(factory = viewModelFactory { initializer { NewAccountViewModel(ledger) } })
                NewAccountScreen(
                    viewModel = viewModel,
                    onOpened = { account ->
                        ledgerViewModel.choose(account.id)
                        navController.backToLedger()
                    },
                    onBack = { navController.backToLedger() },
                )
            }
            composable(Route.NEW_ENTRY) { entry ->
                // The route always carries the id; a missing one reads as an account that is gone.
                val accountId = entry.arguments?.getString(Route.ACCOUNT_ID).orEmpty()
                val viewModel: EntryViewModel = viewModel(factory = viewModelFactory { initializer { EntryViewModel(ledger, accountId) } })
                EntryScreen(viewModel = viewModel, onClose = { navController.backToLedger() })
            }
            composable(Route.EDIT_ENTRY) { entry ->
                // Missing ids read as a row that is gone, which the screen says plainly.
                val accountId = entry.arguments?.getString(Route.ACCOUNT_ID).orEmpty()
                val transactionId = entry.arguments?.getString(Route.TRANSACTION_ID).orEmpty()
                val viewModel: EntryViewModel = viewModel(
                    factory = viewModelFactory { initializer { EntryViewModel(ledger, accountId, editingId = transactionId) } },
                )
                EntryScreen(viewModel = viewModel, onClose = { navController.backToLedger() })
            }
        }
    }
}

/** A place the bottom bar goes to. */
private enum class Place(val route: String, val label: String, val icon: Int) {
    LEDGER(Route.LEDGER, "Ledger", R.drawable.ic_ledger),
    INSIGHTS(Route.INSIGHTS, "Insights", R.drawable.ic_insights),
    BUDGETS(Route.BUDGETS, "Budgets", R.drawable.ic_budgets),
    REPEATING(Route.REPEATING, "Repeating", R.drawable.ic_repeating),
}

/** The destinations the bar is shown on and goes between; the forms open over it. */
private val TOP_LEVEL = Place.entries

/**
 * The platform's navigation bar on raised paper under a hairline. The current place is ink at
 * 800 on a pill tinted 16% note green; the others are quiet ink, a colour rather than a fade.
 */
@Composable
private fun PlacesBar(current: String?, onGo: (String) -> Unit) {
    val palette = MoneytrackTheme.palette
    // Primary rather than note, so the current place still shows on the dark scheme's paper.
    val accent = MaterialTheme.colorScheme.primary
    Column {
        HorizontalDivider(color = palette.rule)
        NavigationBar(containerColor = palette.surface) {
            TOP_LEVEL.forEach { place ->
                val isCurrent = current == place.route
                NavigationBarItem(
                    selected = isCurrent,
                    onClick = { onGo(place.route) },
                    icon = { Icon(painterResource(place.icon), contentDescription = null) },
                    label = {
                        Text(place.label, style = MaterialTheme.typography.labelMedium, fontWeight = if (isCurrent) FontWeight.ExtraBold else FontWeight.SemiBold)
                    },
                    colors = NavigationBarItemDefaults.colors(
                        selectedIconColor = accent,
                        selectedTextColor = palette.ink,
                        indicatorColor = accent.copy(alpha = INDICATOR_TINT).compositeOver(palette.surface),
                        unselectedIconColor = palette.ink3,
                        unselectedTextColor = palette.ink3,
                    ),
                )
            }
        }
    }
}

/** How much note green tints the current place's pill. */
private const val INDICATOR_TINT = 0.16f

/**
 * Goes to a top-level place the way a navigation bar should: one copy of each on the back
 * stack, and each keeps where it was — the month picked, the tab open — for coming back to.
 */
private fun NavHostController.goTo(route: String) {
    navigate(route) {
        popUpTo(graph.findStartDestination().id) { saveState = true }
        launchSingleTop = true
        restoreState = true
    }
}

/**
 * Closes whatever is open by returning to the ledger, by name rather than by one step.
 * A second close — a double tap, or a close landing as a save finishes — finds the ledger
 * already on top and does nothing, where a second plain pop would remove the ledger itself.
 */
internal fun NavHostController.backToLedger() {
    popBackStack(Route.LEDGER, inclusive = false)
}
