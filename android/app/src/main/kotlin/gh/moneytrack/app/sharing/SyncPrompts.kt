package gh.moneytrack.app.sharing

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import gh.moneytrack.app.theme.MoneytrackTheme
import gh.moneytrack.app.ui.Spacing

/**
 * Gives [access] a way to show Google's sign-in while this is on screen. Put it once, high in
 * the activity's content: the answer survives a turned screen because it waits in [access].
 */
@Composable
fun GoogleSignInHost(access: PlayGoogleAccess) {
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartIntentSenderForResult(), access::resolved)
    DisposableEffect(launcher) {
        access.attach(launcher)
        onDispose { access.detach(launcher) }
    }
}

/** A strip over the navigation bar when an automatic sync needs the person to sign in again. */
@Composable
fun SignInAgainBar(onSignIn: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = Spacing.GUTTER, vertical = Spacing.C1)
            .semantics { liveRegion = LiveRegionMode.Polite },
        horizontalArrangement = Arrangement.spacedBy(Spacing.C2),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(SIGN_IN_AGAIN, style = MaterialTheme.typography.bodyMedium, color = MoneytrackTheme.palette.ink2, modifier = Modifier.weight(1f))
        TextButton(onClick = onSignIn) { Text("Sign in") }
    }
}
