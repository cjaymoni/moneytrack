package gh.moneytrack.app

import androidx.compose.material3.Text
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.navigation.compose.ComposeNavigator
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.testing.TestNavHostController
import androidx.test.ext.junit.runners.AndroidJUnit4
import kotlin.test.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Closing a screen twice — a double tap, or a close landing as a save finishes — must leave
 * the ledger showing. A plain pop, done twice, would remove the ledger and leave nothing.
 */
@RunWith(AndroidJUnit4::class)
class BackToLedgerTest {
    @get:Rule
    val compose = createComposeRule()

    private lateinit var navigation: TestNavHostController

    private fun showApp() {
        compose.setContent {
            navigation = TestNavHostController(LocalContext.current).apply {
                navigatorProvider.addNavigator(ComposeNavigator())
            }
            NavHost(navigation, startDestination = Route.LEDGER) {
                composable(Route.LEDGER) { Text("The ledger") }
                composable(Route.NEW_ACCOUNT) { Text("A new account") }
                composable(Route.NEW_ENTRY) { Text("A new entry") }
            }
        }
    }

    @Test
    fun closingAnEntryTwiceLeavesTheLedgerShowing() {
        showApp()
        compose.runOnUiThread { navigation.navigate(Route.newEntry("an-account")) }
        compose.onNodeWithText("A new entry").assertExists()

        compose.runOnUiThread {
            navigation.backToLedger()
            navigation.backToLedger()
        }

        compose.onNodeWithText("The ledger").assertExists()
        compose.runOnUiThread { assertEquals(Route.LEDGER, navigation.currentDestination?.route) }
    }

    @Test
    fun closingANewAccountTwiceLeavesTheLedgerShowing() {
        showApp()
        compose.runOnUiThread { navigation.navigate(Route.NEW_ACCOUNT) }

        compose.runOnUiThread {
            navigation.backToLedger()
            navigation.backToLedger()
        }

        compose.onNodeWithText("The ledger").assertExists()
    }
}
