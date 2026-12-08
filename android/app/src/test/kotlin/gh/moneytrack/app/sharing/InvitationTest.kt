package gh.moneytrack.app.sharing

import com.google.zxing.BinaryBitmap
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.io.ByteArrayInputStream
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertFalse

class InvitationTest {
    @Test
    fun `the QR code reads back as the invitation`() {
        val code = "MT1:" + "A".repeat(180)
        val matrix = invitationQr(code)
        assertEquals(matrix.width, matrix.height)
        assertEquals(code, decode(matrix))
    }

    @Test
    fun `the QR code keeps a four-module quiet zone`() {
        val matrix = invitationQr("MT1:short")
        for (i in 0 until matrix.width) {
            for (edge in 0 until 4) {
                assertFalse(matrix[i, edge] || matrix[edge, i] || matrix[i, matrix.height - 1 - edge] || matrix[matrix.width - 1 - edge, i])
            }
        }
    }

    @Test
    fun `an invitation file is read whole up to the cap`() {
        val bytes = ByteArray(MOST_INVITATION_BYTES) { it.toByte() }
        assertContentEquals(bytes, readCapped(ByteArrayInputStream(bytes)))
        assertContentEquals(ByteArray(0), readCapped(ByteArrayInputStream(ByteArray(0))))
    }

    @Test
    fun `a file past the cap is refused`() {
        assertFailsWith<TooLargeForAnInvitation> { readCapped(ByteArrayInputStream(ByteArray(MOST_INVITATION_BYTES + 1))) }
        assertFailsWith<TooLargeForAnInvitation> { readCapped(ByteArrayInputStream(ByteArray(11)), most = 10) }
    }

    /** Decodes [matrix] as a camera would see it: four pixels a module, black on white. */
    private fun decode(matrix: com.google.zxing.common.BitMatrix): String {
        val scale = 4
        val side = matrix.width * scale
        val pixels = IntArray(side * side) { index ->
            val x = (index % side) / scale
            val y = (index / side) / scale
            if (matrix[x, y]) BLACK else WHITE
        }
        return QRCodeReader().decode(BinaryBitmap(HybridBinarizer(RGBLuminanceSource(side, side, pixels)))).text
    }

    private companion object {
        const val BLACK = 0xFF000000.toInt()
        const val WHITE = 0xFFFFFFFF.toInt()
    }
}
