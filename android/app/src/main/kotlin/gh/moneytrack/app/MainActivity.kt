package gh.moneytrack.app

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Spacing
import gh.moneytrack.app.ui.reported
import gh.moneytrack.core.Ledger
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Deferred

/** The one activity. It waits for the ledger to open, then hands it to the screens. */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val app = application as MoneytrackApp
        setContent {
            MoneytrackTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Opening(app)
                }
            }
        }
    }
}

/** What the ledger is doing before any screen can show it. */
internal sealed interface Opened {
    data object Waiting : Opened
    data class Open(val ledger: Ledger) : Opened
    /** It would not open. The detail is in the log; the screen offers to try again. */
    data object Refused : Opened
}

/**
 * Waits for [opening] and says how it went. A ledger that will not open — a key the
 * Keystore lost, a file another build wrote — is a screen that says so, not a crash.
 */
internal suspend fun awaitOpened(opening: Deferred<Ledger>): Opened = try {
    Opened.Open(opening.await())
} catch (cancelled: CancellationException) {
    throw cancelled
} catch (failure: Exception) {
    reported(LEDGER_WOULD_NOT_OPEN, "open the ledger", failure)
    Opened.Refused
}

/** What the person is told when the ledger will not open. */
internal const val LEDGER_WOULD_NOT_OPEN = "The ledger on this phone would not open. Nothing in it has been changed."


@Composable
private fun Opening(app: MoneytrackApp) {
    var opened: Opened by remember { mutableStateOf(Opened.Waiting) }
    // Each try is a new key, so "Try again" reruns the effect and asks the app afresh.
    var tries by remember { mutableIntStateOf(0) }
    LaunchedEffect(tries) { opened = awaitOpened(app.ledger()) }
    when (val state = opened) {
        // Opening takes a few milliseconds; a loading screen would only flash.
        Opened.Waiting -> Unit
        is Opened.Open -> AppNavigation(state.ledger)
        Opened.Refused -> Column(
            Modifier.safeDrawingPadding().padding(Spacing.GUTTER),
            verticalArrangement = Arrangement.spacedBy(Spacing.C4),
        ) {
            Text(LEDGER_WOULD_NOT_OPEN, style = MaterialTheme.typography.bodyLarge)
            OutlinedButton(
                onClick = {
                    opened = Opened.Waiting
                    tries += 1
                },
            ) { Text("Try again") }
        }
    }
}
