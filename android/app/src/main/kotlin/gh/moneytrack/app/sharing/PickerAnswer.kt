package gh.moneytrack.app.sharing

import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/** The asset the shared Picker page is bundled as (`shared/google-picker/picker.html`). */
const val PICKER_ASSET = "picker.html"

/**
 * The address the Picker page is loaded under. Google's Picker needs an https origin; nothing
 * is fetched from it, since the page comes from the app's assets.
 */
const val PICKER_BASE_URL = "https://localhost/"

/** The name the page posts its answer to: `window.MoneytrackPicker.postMessage(text)`. */
const val PICKER_BRIDGE = "MoneytrackPicker"

/** What the Picker page answered, once. */
sealed interface PickerAnswer {
    /** The person picked these files. */
    data class Picked(val ids: List<String>) : PickerAnswer

    /** The person closed the Picker. */
    data object Cancelled : PickerAnswer

    /** The page or Google's Picker failed, for [reason]; also an answer this app cannot read. */
    data class Failed(val reason: String) : PickerAnswer
}

/** Reads the page's answer: `{"action":"picked","ids":[...]}`, `{"action":"cancelled"}` or `{"action":"failed","reason":"..."}`. */
fun pickerAnswer(text: String): PickerAnswer = try {
    val answer = JSONObject(text)
    when (val action = answer.optString(ACTION)) {
        PICKED -> PickerAnswer.Picked(ids(answer.getJSONArray(IDS)))
        CANCELLED -> PickerAnswer.Cancelled
        FAILED -> PickerAnswer.Failed(answer.optString(REASON).ifEmpty { "no reason given" })
        else -> PickerAnswer.Failed("unknown action “$action”")
    }
} catch (unreadable: JSONException) {
    PickerAnswer.Failed("unreadable answer: ${unreadable.message}")
}

private fun ids(array: JSONArray): List<String> = List(array.length()) { array.getString(it) }

/** What a Picker answer means for the shared ledger's slots. */
sealed interface PickOutcome {
    /** Every slot was picked: this phone can reach them all. */
    data object All : PickOutcome

    /** Only [picked] of the [needed] slots were picked, or the Picker was closed (0). */
    data class TooFew(val picked: Int, val needed: Int) : PickOutcome

    /** The Picker did not open or broke, for [reason], which is for the log. */
    data class Failed(val reason: String) : PickOutcome
}

/**
 * Weighs [answer] against [slotIds]. Files picked that are not slots are ignored; the Picker
 * only shows the slots, so one would mean nothing more than a stale list.
 */
fun pickOutcome(answer: PickerAnswer, slotIds: List<String>): PickOutcome = when (answer) {
    is PickerAnswer.Picked -> {
        val picked = slotIds.toSet().count(answer.ids.toSet()::contains)
        val needed = slotIds.toSet().size
        if (picked == needed) PickOutcome.All else PickOutcome.TooFew(picked, needed)
    }
    PickerAnswer.Cancelled -> PickOutcome.TooFew(0, slotIds.toSet().size)
    is PickerAnswer.Failed -> PickOutcome.Failed(answer.reason)
}

/**
 * The script that opens the Picker once the page has loaded. Built as JSON, so nothing in a
 * value can break out of the call.
 */
fun openPickerScript(token: String, apiKey: String, appId: String, fileIds: List<String>): String {
    val settings = JSONObject()
        .put("token", token)
        .put("apiKey", apiKey)
        .put("appId", appId)
        .put("fileIds", JSONArray(fileIds))
    return "openPicker($settings);"
}

private const val ACTION = "action"
private const val IDS = "ids"
private const val REASON = "reason"
private const val PICKED = "picked"
private const val CANCELLED = "cancelled"
private const val FAILED = "failed"
