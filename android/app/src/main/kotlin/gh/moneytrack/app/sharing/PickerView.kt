package gh.moneytrack.app.sharing

import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import gh.moneytrack.app.ui.logFailure
import java.io.IOException

/**
 * The shared Picker page (`shared/google-picker/picker.html`, bundled as an asset) in a web
 * view, opened on [slotIds] with [token]. The page answers once, through [onAnswer], with the
 * JSON text it posted; see [pickerAnswer].
 *
 * Locked down, because the page holds a Drive token: its answer is taken only from the page's
 * own top frame at [PICKER_ORIGIN] (a message listener, not a JavaScript interface every frame
 * could call), navigation stays on Google's Picker hosts ([isPickerNavigation]) and anything
 * else opens outside the app, and Google's cookies and storage are cleared when it closes.
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun PickerView(
    token: String,
    apiKey: String,
    appId: String,
    slotIds: List<String>,
    onAnswer: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val answer by rememberUpdatedState(onAnswer)
    AndroidView(
        modifier = modifier,
        factory = { context ->
            val client = PickerClient(openPickerScript(token, apiKey, appId, slotIds)) { text -> answer(text) }
            WebView(context).apply {
                webViewClient = client
                if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
                    post { answer(PICKER_UNSUPPORTED) }
                    return@apply
                }
                settings.javaScriptEnabled = true
                // The Picker needs nothing on the phone, and its frames load freely while the
                // view holds a Drive token: no files, no content providers, no location.
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.setGeolocationEnabled(false)
                // Google's Picker keeps its state in storage and its session in cookies set
                // from its own frame, a third party to the page's origin.
                settings.domStorageEnabled = true
                CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
                // Answers on the main thread, and only from the page's own top frame. Checked
                // again here, where lint can see it, though the early return covers it.
                if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
                    WebViewCompat.addWebMessageListener(this, PICKER_BRIDGE, setOf(PICKER_ORIGIN)) { _, message, _, isMainFrame, _ ->
                        val text = message.data
                        if (isMainFrame && text != null) answer(text)
                    }
                }
                val page = pickerPage(context)
                if (page == null) {
                    post { answer(PICKER_PAGE_MISSING) }
                    return@apply
                }
                // The history URL too: without it the page is reported as about:blank, and
                // onPageFinished would never see the address it waits for to open the Picker.
                loadDataWithBaseURL(PICKER_BASE_URL, page, "text/html", Charsets.UTF_8.name(), PICKER_BASE_URL)
            }
        },
        onRelease = { view ->
            if (!(view.webViewClient as PickerClient).isGone) view.destroy()
            forgetPickerSession()
        },
    )
}

/** Clears what Google's Picker left in the app's web views: its cookies and its storage. */
fun forgetPickerSession() {
    CookieManager.getInstance().removeAllCookies(null)
    WebStorage.getInstance().deleteAllData()
}

/** The page's origin, the only one whose messages are taken. */
const val PICKER_ORIGIN = "https://localhost"

/** The hosts Google's Picker loads and navigates within. */
private val PICKER_HOSTS = setOf("localhost", "docs.google.com", "accounts.google.com", "apis.google.com", "drive.google.com")

/** Google serves the Picker's own content from subdomains of this. */
private const val GOOGLE_CONTENT_SUFFIX = ".googleusercontent.com"

private const val HTTPS = "https"

/**
 * Whether the Picker's web view may go to [scheme]://[host]; a page anywhere else opens
 * outside the app. Only the page itself is held to the list: Google's frames inside it load
 * what they need (about:srcdoc, blob:, other hosts), since only the page's own main frame on
 * localhost can answer for it. iOS draws the same line.
 */
fun isPickerNavigation(scheme: String?, host: String?, isMainFrame: Boolean = true): Boolean {
    if (!isMainFrame) return true
    if (scheme != HTTPS || host == null) return false
    val lower = host.lowercase()
    return lower in PICKER_HOSTS || lower.endsWith(GOOGLE_CONTENT_SUFFIX)
}

/** Said to [pickerAnswer] when the bundled page is not there, so it reads as a failure. */
private const val PICKER_PAGE_MISSING = """{"action":"failed","reason":"the picker page is missing from the app"}"""

/** Said when this phone's web view is too old to take the page's answer safely. */
private const val PICKER_UNSUPPORTED = """{"action":"failed","reason":"this phone's web view cannot take the picker's answer"}"""

/** Said when the web view's renderer died. */
private const val PICKER_RENDERER_GONE = """{"action":"failed","reason":"the picker's web view stopped"}"""

private fun pickerPage(context: Context): String? = try {
    context.assets.open(PICKER_ASSET).bufferedReader().use { it.readText() }
} catch (missing: IOException) {
    logFailure("read the bundled picker page", missing)
    null
}

/** Opens the Picker once the page has loaded, and keeps navigation to Google's Picker hosts. */
private class PickerClient(private val openPicker: String, private val answer: (String) -> Unit) : WebViewClient() {
    private var isOpened = false

    /** The renderer died and this view was destroyed with it. */
    var isGone = false
        private set

    override fun onPageFinished(view: WebView, url: String?) {
        // Only the page itself, once: Google's frames finishing later must not open a second Picker.
        if (isOpened || url != PICKER_BASE_URL) return
        isOpened = true
        view.evaluateJavascript(openPicker, null)
    }

    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
        if (isPickerNavigation(request.url.scheme, request.url.host, request.isForMainFrame)) return false
        // A web page the list does not allow goes to the person's browser instead. Any other
        // scheme — another app's deep link, market:, tel: — is dropped, as iOS does.
        if (request.url.scheme != HTTPS) {
            logFailure("follow a link from the picker", IllegalArgumentException("refused scheme ${request.url.scheme}"))
            return true
        }
        try {
            view.context.startActivity(Intent(Intent.ACTION_VIEW, request.url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (missing: ActivityNotFoundException) {
            logFailure("open a link from the picker outside the app", missing)
        }
        return true
    }

    /** A dead renderer takes the page with it: the view goes, and the flow hears it failed. */
    override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
        logFailure("keep the picker's web view running", IllegalStateException("renderer gone, crashed=${detail.didCrash()}"))
        isGone = true
        (view.parent as? ViewGroup)?.removeView(view)
        view.destroy()
        answer(PICKER_RENDERER_GONE)
        return true
    }
}
