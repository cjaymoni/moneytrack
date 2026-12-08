package gh.moneytrack.app.sharing

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue
import org.json.JSONObject

class PickerAnswerTest {
    private val slots = listOf("slot-a", "slot-b", "slot-c")

    @Test
    fun `the page's three answers are read`() {
        assertEquals(PickerAnswer.Picked(listOf("slot-a", "slot-b")), pickerAnswer("""{"action":"picked","ids":["slot-a","slot-b"]}"""))
        assertEquals(PickerAnswer.Cancelled, pickerAnswer("""{"action":"cancelled"}"""))
        assertEquals(PickerAnswer.Failed("could not load Google's picker"), pickerAnswer("""{"action":"failed","reason":"could not load Google's picker"}"""))
    }

    @Test
    fun `an answer this app cannot read is a failure, never a pick`() {
        assertIs<PickerAnswer.Failed>(pickerAnswer("not json"))
        assertIs<PickerAnswer.Failed>(pickerAnswer(""))
        assertIs<PickerAnswer.Failed>(pickerAnswer("""{"action":"picked"}"""), "picked with no ids")
        assertIs<PickerAnswer.Failed>(pickerAnswer("""{"action":"picked","ids":"slot-a"}"""), "ids not a list")
        assertEquals(PickerAnswer.Failed("unknown action “opened”"), pickerAnswer("""{"action":"opened"}"""))
        assertEquals(PickerAnswer.Failed("no reason given"), pickerAnswer("""{"action":"failed"}"""))
    }

    @Test
    fun `every slot picked is all, whatever the order`() {
        assertEquals(PickOutcome.All, pickOutcome(PickerAnswer.Picked(listOf("slot-c", "slot-a", "slot-b")), slots))
    }

    @Test
    fun `files that are not slots do not count, and neither does a slot picked twice`() {
        assertEquals(PickOutcome.All, pickOutcome(PickerAnswer.Picked(slots + "something-else"), slots))
        assertEquals(PickOutcome.TooFew(1, 3), pickOutcome(PickerAnswer.Picked(listOf("slot-a", "slot-a", "other")), slots))
    }

    @Test
    fun `some slots, none, or a closed picker is too few`() {
        assertEquals(PickOutcome.TooFew(2, 3), pickOutcome(PickerAnswer.Picked(listOf("slot-a", "slot-b")), slots))
        assertEquals(PickOutcome.TooFew(0, 3), pickOutcome(PickerAnswer.Picked(emptyList()), slots))
        assertEquals(PickOutcome.TooFew(0, 3), pickOutcome(PickerAnswer.Cancelled, slots))
    }

    @Test
    fun `a failed picker stays a failure with its reason`() {
        assertEquals(PickOutcome.Failed("offline"), pickOutcome(PickerAnswer.Failed("offline"), slots))
    }

    @Test
    fun `the open script carries every setting as JSON the page reads back exactly`() {
        val script = openPickerScript("tok\"en');alert(1)//", "key-1", "1234", slots)
        assertTrue(script.startsWith("openPicker(") && script.endsWith(");"))
        val settings = JSONObject(script.removePrefix("openPicker(").removeSuffix(");"))
        assertEquals("tok\"en');alert(1)//", settings.getString("token"))
        assertEquals("key-1", settings.getString("apiKey"))
        assertEquals("1234", settings.getString("appId"))
        assertEquals(slots, List(settings.getJSONArray("fileIds").length()) { settings.getJSONArray("fileIds").getString(it) })
    }
}
