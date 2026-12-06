package gh.moneytrack.app.ui

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class FigureTest {
    @Test
    fun `a leading minus is set apart in the interface face`() {
        val figure = signedFigure("${MINUS}1,250.00")
        assertEquals("${MINUS}1,250.00", figure.text)
        val sign = figure.spanStyles.single()
        assertEquals(0 until 1, sign.start until sign.end)
        assertEquals(gh.moneytrack.app.theme.Hanken, sign.item.fontFamily)
    }

    @Test
    fun `a hyphen is printed as the true minus sign`() {
        assertEquals("${MINUS}4.50", signedFigure("-4.50").text)
    }

    @Test
    fun `a plus is set apart too, and an unsigned figure is left alone`() {
        assertEquals(1, signedFigure("+20.00").spanStyles.size)
        val plain = signedFigure("20.00")
        assertEquals("20.00", plain.text)
        assertTrue(plain.spanStyles.isEmpty())
    }

    @Test
    fun `an empty figure stays empty`() {
        assertEquals("", signedFigure("").text)
    }
}
