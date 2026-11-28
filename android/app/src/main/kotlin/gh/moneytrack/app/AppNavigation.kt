package gh.moneytrack.app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import gh.moneytrack.app.accounts.NewAccountScreen
import gh.moneytrack.app.accounts.NewAccountViewModel
import gh.moneytrack.app.entry.EntryScreen
import gh.moneytrack.app.entry.EntryViewModel
import gh.moneytrack.app.ledger.LedgerScreen
import gh.moneytrack.app.ledger.LedgerViewModel
import gh.moneytrack.core.Ledger

/** Where the app can be. Plain routes: none of them carries more than an id. */
internal object Route {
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
                onRetry = ledgerViewModel::retry,
            )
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

/**
 * Closes whatever is open by returning to the ledger, by name rather than by one step.
 * A second close — a double tap, or a close landing as a save finishes — finds the ledger
 * already on top and does nothing, where a second plain pop would remove the ledger itself.
 */
internal fun NavHostController.backToLedger() {
    popBackStack(Route.LEDGER, inclusive = false)
}
