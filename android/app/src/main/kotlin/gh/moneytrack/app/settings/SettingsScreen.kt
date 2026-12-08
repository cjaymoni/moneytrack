package gh.moneytrack.app.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import gh.moneytrack.app.R
import gh.moneytrack.app.insights.Choice
import gh.moneytrack.app.insights.Help
import gh.moneytrack.app.insights.SectionHeading
import gh.moneytrack.app.ui.Spacing

/** Said under "About": where a person's money lives, now that nothing leaves the phone. */
const val ABOUT_LOCAL =
    "Everything you enter stays on this phone, encrypted. There is no account to sign in to and no server: " +
        "nothing leaves the phone unless you save or share it yourself."

/** Said under "Shared ledger" in Settings. */
const val SHARED_LEDGER_HELP = "Share this ledger with someone, or between your own phones, through Google Drive."

/** The things set once and rarely touched: how it looks, the categories, sharing, backups, erasing, and where your money lives. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(
    appearance: AppearanceSetting,
    backups: BackupViewModel,
    onCategories: () -> Unit,
    onSharedLedger: () -> Unit,
    isSyncRunning: Boolean,
    onErase: suspend () -> Unit,
    onBack: () -> Unit,
) {
    val chosen by appearance.choice.collectAsStateWithLifecycle()
    val lastBackup by backups.lastBackup.collectAsStateWithLifecycle()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Settings") },
                navigationIcon = {
                    IconButton(onClick = onBack) { Icon(painterResource(R.drawable.ic_arrow_back), contentDescription = "Back") }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.background),
            )
        },
    ) { padding ->
        Column(
            Modifier.padding(padding).fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = Spacing.GUTTER, vertical = Spacing.C4),
            verticalArrangement = Arrangement.spacedBy(Spacing.C6),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                SectionHeading("Appearance")
                Help("Auto follows your phone's light or dark setting.")
                Choice(Appearance.entries, chosen, Appearance::label, onChoose = appearance::choose)
            }
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                SectionHeading("Categories")
                Help("Add, rename or delete the categories your transactions are filed under.")
                OutlinedButton(onClick = onCategories) { Text("Manage categories") }
            }
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                SectionHeading("Shared ledger")
                Help(SHARED_LEDGER_HELP)
                OutlinedButton(onClick = onSharedLedger) { Text("Shared ledger") }
            }
            BackupSection(backups, isSyncRunning)
            EraseSection(lastBackup, onErase)
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.C2)) {
                SectionHeading("About")
                Help(ABOUT_LOCAL)
            }
        }
    }
}
