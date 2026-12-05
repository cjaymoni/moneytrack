package gh.moneytrack.app

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import androidx.activity.SystemBarStyle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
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
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.settings.isDark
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
            val appearance by app.appearance.choice.collectAsStateWithLifecycle()
            val dark = isDark(appearance, isSystemInDarkTheme())
            // The bars' icons follow the app's choice, not the phone's: a dark screen on a
            // phone set to light would otherwise get dark icons on a dark bar.
            LaunchedEffect(dark) {
                enableEdgeToEdge(
                    statusBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { dark },
                    navigationBarStyle = SystemBarStyle.auto(LIGHT_SCRIM, DARK_SCRIM) { dark },
                )
            }
            MoneytrackTheme(isDark = dark) {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Opening(app, onErase = { erase(app) })
                }
            }
        }
    }
}

/**
 * Erases everything, then starts this activity afresh. Finishing, not recreating: a
 * recreated activity keeps its ViewModels, and every one of them holds the erased ledger.
 */
private suspend fun MainActivity.erase(app: MoneytrackApp) {
    app.erase().await()
    startActivity(Intent(this, MainActivity::class.java))
    finish()
}

/**
 * The navigation bar's scrims, as `enableEdgeToEdge` paints them by default. Plain ARGB
 * numbers: this file is loaded by JVM tests, where `Color.argb` does not exist.
 */
private const val LIGHT_SCRIM = 0xE6FFFFFF.toInt()
private const val DARK_SCRIM = 0x801B1B1B.toInt()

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
private fun Opening(app: MoneytrackApp, onErase: suspend () -> Unit) {
    var opened: Opened by remember { mutableStateOf(Opened.Waiting) }
    // Each try is a new key, so "Try again" reruns the effect and asks the app afresh.
    var tries by remember { mutableIntStateOf(0) }
    LaunchedEffect(tries) { opened = awaitOpened(app.ledger()) }
    when (val state = opened) {
        // Opening takes a few milliseconds; a loading screen would only flash.
        Opened.Waiting -> Unit
        is Opened.Open -> AppNavigation(state.ledger, app.appearance, app.settings, onErase)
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
