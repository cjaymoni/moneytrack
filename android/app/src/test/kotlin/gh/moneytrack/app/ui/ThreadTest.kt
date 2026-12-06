package gh.moneytrack.app.ui

import kotlin.test.Test
import kotlin.test.assertEquals

class ThreadTest {
    @Test
    fun `the weave grows in seven whole steps and is complete only at the end`() {
        assertEquals(0f, wovenFraction(0f))
        assertEquals(0f, wovenFraction(0.1f))
        assertEquals(1f / 7, wovenFraction(0.15f), 0.0001f)
        assertEquals(6f / 7, wovenFraction(0.99f), 0.0001f)
        assertEquals(1f, wovenFraction(1f))
    }

    @Test
    fun `progress outside the weave is held to it`() {
        assertEquals(0f, wovenFraction(-0.5f))
        assertEquals(1f, wovenFraction(3f))
    }
}
