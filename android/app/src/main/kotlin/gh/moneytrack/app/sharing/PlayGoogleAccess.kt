package gh.moneytrack.app.sharing

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import androidx.activity.result.ActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.IntentSenderRequest
import com.google.android.gms.auth.api.identity.AuthorizationRequest
import com.google.android.gms.auth.api.identity.ClearTokenRequest
import com.google.android.gms.auth.api.identity.Identity
import com.google.android.gms.common.api.Scope
import gh.moneytrack.app.ui.logFailure
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withContext

/**
 * Google's sign-in for [DRIVE_FILE_SCOPE], through Play services' authorization client. No
 * client id in code: Google matches this package and its signing key to the project's Android
 * client (docs/google-setup.md).
 *
 * Google's own screens are launched through a launcher the activity [attach]es, and their
 * answer comes back through [resolved]. The waiting answer lives here, in the process, so a
 * screen turned while Google's sign-in is up still delivers it. What each answer means is
 * decided in [authorizedOutcome] and [resolvedOutcome], which are tested; this is the glue.
 */
class PlayGoogleAccess(context: Context) : GoogleAccess {
    private val client = Identity.getAuthorizationClient(context.applicationContext)
    private val request = AuthorizationRequest.builder().setRequestedScopes(listOf(Scope(DRIVE_FILE_SCOPE))).build()

    /** One Google screen at a time: a second asker waits for the first to finish. */
    private val resolving = Mutex()

    // Touched on the main thread only.
    private var launcher: ActivityResultLauncher<IntentSenderRequest>? = null
    private var answer: CompletableDeferred<ActivityResult>? = null

    /** The activity's launcher for Google's screens, while it is on screen. */
    fun attach(launcher: ActivityResultLauncher<IntentSenderRequest>) {
        this.launcher = launcher
    }

    fun detach(launcher: ActivityResultLauncher<IntentSenderRequest>) {
        if (this.launcher === launcher) this.launcher = null
    }

    /** Google's screen closed with [result]. */
    fun resolved(result: ActivityResult) {
        answer?.complete(result)
        answer = null
    }

    override suspend fun accessToken(isInteractive: Boolean, refusedToken: String?): TokenResult = withContext(Dispatchers.Main) {
        try {
            refusedToken?.let { clearToken(it, "clear a token Drive refused") }
            val authorized = client.authorize(request).await()
            when (val outcome = authorizedOutcome(authorized.hasResolution(), authorized.accessToken, isInteractive)) {
                is Authorized.Done -> outcome.result
                Authorized.ShowGoogle -> resolve(authorized.pendingIntent ?: error("Google asked for a sign-in and gave nothing to show"))
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            TokenResult.Failed(failure)
        }
    }

    /**
     * Forgets the token Google holds for this app on this phone, on erasing it. Access is not
     * revoked: the `drive.file` grant belongs to the person and the project, so revoking it
     * here would cut off their other devices too. Failures are logged; the erase stands.
     */
    suspend fun signOut() = withContext(Dispatchers.Main) {
        try {
            val authorized = client.authorize(request).await()
            if (!authorized.hasResolution()) authorized.accessToken?.let { clearToken(it, "clear Google's token while erasing") }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            logFailure("ask Google for its token while erasing", failure)
        }
    }

    private suspend fun clearToken(token: String, operation: String) {
        try {
            client.clearToken(ClearTokenRequest.builder().setToken(token).build()).await()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Exception) {
            // Asking anew still might work; the asker hears if it does not.
            logFailure(operation, failure)
        }
    }

    private suspend fun resolve(intent: PendingIntent): TokenResult = resolving.withLock {
        val showing = launcher ?: return TokenResult.Failed(IllegalStateException("no screen to show Google's sign-in on"))
        val waiting = CompletableDeferred<ActivityResult>()
        answer = waiting
        showing.launch(IntentSenderRequest.Builder(intent.intentSender).build())
        val result = waiting.await()
        resolvedOutcome(result.resultCode == Activity.RESULT_OK) { client.getAuthorizationResultFromIntent(result.data).accessToken }
    }
}
