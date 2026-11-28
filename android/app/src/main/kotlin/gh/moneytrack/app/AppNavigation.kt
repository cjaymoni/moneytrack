package gh.moneytrack.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import gh.moneytrack.app.accounts.NewAccountScreen
import gh.moneytrack.app.accounts.NewAccountViewModel
import gh.moneytrack.app.entry.EntryScreen
import gh.moneytrack.app.entry.EntryViewModel
import gh.moneytrack.app.ledger.LedgerScreen
import gh.moneytrack.app.ledger.LedgerState
import gh.moneytrack.app.ledger.LedgerViewModel
import gh.moneytrack.core.Ledger

/** Where the app can be. Plain routes: none of them carries more than an id. */
private object Route {
    const val LEDGER = "ledger"
    const val NEW_ACCOUNT = "accounts/new"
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

    NavHost(navController, startDestination = Route.LEDGER) {
        composable(Route.LEDGER) {
            LedgerScreen(
                state = ledgerState,
                onChooseAccount = ledgerViewModel::choose,
                onNewAccount = { navController.navigate(Route.NEW_ACCOUNT) },
                onNewEntry = { account -> navController.navigate(Route.newEntry(account.id)) },
                onRefile = ledgerViewModel::refile,
                notice = notice,
                onNoticeShown = ledgerViewModel::noticeShown,
            )
        }
        composable(Route.NEW_ACCOUNT) {
            val viewModel: NewAccountViewModel = viewModel(factory = viewModelFactory { initializer { NewAccountViewModel(ledger) } })
            NewAccountScreen(
                viewModel = viewModel,
                onOpened = { account ->
                    ledgerViewModel.choose(account.id)
                    navController.popBackStack(Route.LEDGER, inclusive = false)
                },
                onBack = { navController.popBackStack() },
            )
        }
        composable(Route.NEW_ENTRY) { entry ->
            val accountId = entry.arguments?.getString(Route.ACCOUNT_ID)
            // The entry screen only opens from a ledger that is showing, so the account is
            // in hand. If it has gone since — deleted on another device, one day — go back.
            val account = (ledgerState as? LedgerState.Showing)?.accounts?.firstOrNull { it.id == accountId }
            if (account == null) {
                LaunchedEffect(accountId) { navController.popBackStack() }
                return@composable
            }
            val viewModel: EntryViewModel = viewModel(factory = viewModelFactory { initializer { EntryViewModel(ledger, account) } })
            EntryScreen(viewModel = viewModel, onClose = { navController.popBackStack() })
        }
    }
}
