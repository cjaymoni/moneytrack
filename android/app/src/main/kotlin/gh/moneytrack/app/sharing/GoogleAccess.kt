package gh.moneytrack.app.sharing

/**
 * The one Google scope the shared ledger asks for: files this app made, or that the person
 * picked in Google's Picker. Anything broader means Google's yearly security assessment
 * (docs/PLAN.md, "Sync").
 */
const val DRIVE_FILE_SCOPE = "https://www.googleapis.com/auth/drive.file"

/** What asking Google for an access token came to. */
sealed interface TokenResult {
    /** A token for [DRIVE_FILE_SCOPE]. Kept out of [toString], which might reach a log. */
    class Granted(val token: String) : TokenResult {
        override fun toString() = "Granted(token hidden)"
    }

    /** No token without the person: they have not signed in yet, or Google wants them to again. */
    data object NeedsSignIn : TokenResult

    /** The person closed Google's sign-in without finishing it. */
    data object Declined : TokenResult

    /** Google could not be asked: no connection, Play services missing, or no screen to ask on. */
    class Failed(val cause: Throwable) : TokenResult {
        override fun toString() = "Failed(${cause::class.simpleName})"
    }
}

/**
 * Asks Google for an access token, behind an interface so the sharing logic is tested with a
 * fake. Asked afresh before every call that reaches Drive: once access is granted Google
 * answers without showing anything, and a token is never kept here.
 */
interface GoogleAccess {
    /**
     * A token for [DRIVE_FILE_SCOPE]. When Google needs the person, [isInteractive] says
     * whether to show its sign-in ([TokenResult.Granted] or [TokenResult.Declined]) or to
     * answer [TokenResult.NeedsSignIn] at once, as an automatic sync must.
     *
     * [refusedToken] is a token Drive just refused ([uniffi.mt_ffi.ShareException.SignIn]):
     * Google may still hold it as unexpired after access was revoked, so it is cleared from
     * Google's cache first, or the same dead token would come back.
     */
    suspend fun accessToken(isInteractive: Boolean, refusedToken: String? = null): TokenResult
}

/** What Google's first answer to an authorization means. */
sealed interface Authorized {
    /** Settled without showing anything. */
    data class Done(val result: TokenResult) : Authorized

    /** Google needs the person: show its screen. */
    data object ShowGoogle : Authorized
}

/** Google's answer to `authorize`, as [hasResolution] and [accessToken] give it, for an [isInteractive] caller. */
fun authorizedOutcome(hasResolution: Boolean, accessToken: String?, isInteractive: Boolean): Authorized = when {
    !hasResolution -> Authorized.Done(tokenOrFailure(accessToken))
    isInteractive -> Authorized.ShowGoogle
    else -> Authorized.Done(TokenResult.NeedsSignIn)
}

/** How Google's screen ended: [isOk] when the person finished it, with the result's [accessToken]. */
fun resolvedOutcome(isOk: Boolean, accessToken: () -> String?): TokenResult =
    if (isOk) tokenOrFailure(accessToken()) else TokenResult.Declined

private fun tokenOrFailure(accessToken: String?): TokenResult =
    accessToken?.takeIf(String::isNotEmpty)?.let(TokenResult::Granted)
        ?: TokenResult.Failed(IllegalStateException("Google granted access without a token"))
