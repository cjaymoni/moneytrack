package gh.moneytrack.app.ui

import kotlin.math.hypot
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue

class EngravingTest {
    private val ring = Hypotrochoid(fixed = 96f, rolling = 8f, pen = 14f, turns = 8)

    @Test
    fun `a hypotrochoid starts at the fixed radius less the rolling one, plus the pen`() {
        val first = hypotrochoidPoints(ring, 600).first()
        assertEquals(96f - 8f + 14f, first.x, 0.001f)
        assertEquals(0f, first.y, 0.001f)
    }

    @Test
    fun `it closes on itself after its turns, and never reaches past its outer radius`() {
        val points = hypotrochoidPoints(ring, 600)
        assertEquals(601, points.size)
        assertEquals(points.first().x, points.last().x, 0.01f)
        assertEquals(points.first().y, points.last().y, 0.01f)
        val outer = 96f - 8f + 14f
        assertTrue(points.all { hypot(it.x, it.y) <= outer + 0.001f }, "every point within the fixed radius less the rolling one, plus the pen")
    }

    @Test
    fun `a curve with no steps, no turns or no rolling circle is refused`() {
        assertFailsWith<IllegalArgumentException> { hypotrochoidPoints(ring, 0) }
        assertFailsWith<IllegalArgumentException> { Hypotrochoid(96f, 8f, 14f, 0) }
        assertFailsWith<IllegalArgumentException> { Hypotrochoid(96f, 0f, 14f, 8) }
    }

    @Test
    fun `a seal's initial is the first letter of the name, capitalised`() {
        assertEquals("G", sealInitial("groceries"))
        assertEquals("Ɔ", sealInitial("  ɔdɔ"))
        assertEquals("·", sealInitial("   "))
    }
}
