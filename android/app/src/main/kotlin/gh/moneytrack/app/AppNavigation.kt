package gh.moneytrack.app

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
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
import gh.moneytrack.app.insights.ForecastViewModel
import gh.moneytrack.app.insights.InsightsScreen
import gh.moneytrack.app.insights.SpendingViewModel
import gh.moneytrack.app.insights.TrendsViewModel
import gh.moneytrack.app.ledger.CountIt
import gh.moneytrack.app.ledger.CountItViewModel
import gh.moneytrack.app.ledger.LedgerScreen
import gh.moneytrack.app.ledger.LedgerViewModel
import gh.moneytrack.app.plans.BudgetsScreen
import gh.moneytrack.app.plans.BudgetsViewModel
import gh.moneytrack.app.plans.RecurringScreen
import gh.moneytrack.app.plans.RecurringViewModel
import gh.moneytrack.app.sorting.SortScreen
import gh.moneytrack.app.sorting.SortViewModel
import gh.moneytrack.core.Ledger

/** Where the app can be. Plain routes: none of them carries more than an id. */
internal object Route {
    const val LEDGER = "ledger"
    const val INSIGHTS = "insights"
    const val BUDGETS = "budgets"
    const val REPEATING = "repeating"
    const val NEW_ACCOUNT = "accounts/new"
    const val CATEGORIES = "categories"
    const val SORT = "sort"
    const val ACCOUNT_ID = "accountId"
    const val NEW_ENTRY = "entries/new/{$ACCOUNT_ID}"

    fun newEntry(accountId: String) = "entries/new/$accountId"
}

/**
 * The screens and the way between them. System Back is never intercepted: each screen
 * closes by popping, so the predictive back gesture shows where it is going.
 */
@Composable
fun AppNavigation(ledger: Ledger) {
    val navController = rememberNavController()
    // The ledger's ViewModel lives as long as the activity, so the account a person had
    // open is still open when they come back from adding to it.
    val ledgerViewModel: LedgerViewModel = viewModel(factory = viewModelFactory { initializer { LedgerViewModel(ledger) } })
    val ledgerState by ledgerViewModel.state.collectAsStateWithLifecycle()
    val notice by ledgerViewModel.notice.collectAsStateWithLifecycle()

    val current by navController.currentBackStackEntryAsState()
    val place = current?.destination?.route
    Scaffold(
        bottomBar = { if (place in TOP_LEVEL.map { it.route }) PlacesBar(place, onGo = navController::goTo) },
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
                    onRefile = ledgerViewModel::refile,
                    onMarkHappened = ledgerViewModel::markHappened,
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
                    onCategories = { navController.navigate(Route.CATEGORIES) },
                    onSort = { navController.navigate(Route.SORT) },
                )
            }
            composable(Route.INSIGHTS) {
                val spending: SpendingViewModel = viewModel(factory = viewModelFactory { initializer { SpendingViewModel(ledger) } })
                val trends: TrendsViewModel = viewModel(factory = viewModelFactory { initializer { TrendsViewModel(ledger) } })
                val forecast: ForecastViewModel = viewModel(factory = viewModelFactory { initializer { ForecastViewModel(ledger) } })
                InsightsScreen(spending, trends, forecast)
            }
            composable(Route.BUDGETS) {
                val viewModel: BudgetsViewModel = viewModel(factory = viewModelFactory { initializer { BudgetsViewModel(ledger) } })
                BudgetsScreen(viewModel)
            }
            composable(Route.REPEATING) {
                val viewModel: RecurringViewModel = viewModel(factory = viewModelFactory { initializer { RecurringViewModel(ledger) } })
                RecurringScreen(viewModel)
            }
            composable(Route.CATEGORIES) {
                val viewModel: CategoriesViewModel = viewModel(factory = viewModelFactory { initializer { CategoriesViewModel(ledger) } })
                CategoriesScreen(viewModel, onBack = { navController.backToLedger() })
            }
            composable(Route.SORT) {
                val viewModel: SortViewModel = viewModel(factory = viewModelFactory { initializer { SortViewModel(ledger) } })
                SortScreen(viewModel, onBack = { navController.backToLedger() })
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

/** The platform's navigation bar, painted by the theme. */
@Composable
private fun PlacesBar(current: String?, onGo: (String) -> Unit) {
    NavigationBar(containerColor = MaterialTheme.colorScheme.surface) {
        TOP_LEVEL.forEach { place ->
            NavigationBarItem(
                selected = current == place.route,
                onClick = { onGo(place.route) },
                icon = { Icon(painterResource(place.icon), contentDescription = null) },
                label = { Text(place.label) },
            )
        }
    }
}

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
