package gh.moneytrack.app.sharing

import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.common.BitMatrix
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.time.Duration

/** The suffix a sealed invitation is sent under, so the other phone's file picker shows it plainly. */
const val INVITATION_EXTENSION = "mtinvite"

/** What the share sheet is told a sealed invitation is: an opaque file. */
const val INVITATION_MIME_TYPE = "application/octet-stream"

/** The folder under the app's cache where a sealed invitation waits for the share sheet. */
const val INVITATION_SCRATCH = "invitations"

/** The name a sealed invitation is sent under. */
const val INVITATION_FILE_NAME = "moneytrack-invitation.$INVITATION_EXTENSION"

/**
 * How long an invitation stays on screen. The QR code holds the ledger key in the clear, so it
 * closes by itself rather than stay up on a phone left on a table (docs/PLAN.md, "Sync").
 */
val INVITATION_SHOWN_FOR: Duration = Duration.ofMinutes(3)

/** Far beyond any sealed invitation, which is a few hundred bytes; anything larger is not one. */
const val MOST_INVITATION_BYTES = 64 * 1024

/** A picked file larger than [MOST_INVITATION_BYTES]. */
class TooLargeForAnInvitation : IOException("the file is larger than any invitation")

/** Reads [input] whole, refusing with [TooLargeForAnInvitation] past [most] bytes. */
fun readCapped(input: InputStream, most: Int = MOST_INVITATION_BYTES): ByteArray {
    // Not `readNBytes`: Android has it only from API 33.
    val read = ByteArrayOutputStream()
    val buffer = ByteArray(READ_BUFFER_BYTES)
    while (true) {
        val count = input.read(buffer)
        if (count < 0) return read.toByteArray()
        if (read.size() + count > most) throw TooLargeForAnInvitation()
        read.write(buffer, 0, count)
    }
}

private const val READ_BUFFER_BYTES = 8 * 1024

/**
 * The QR code for [code], one cell per module with a four-module quiet zone, as scanners
 * expect. Medium error correction: the code is shown on a clean screen, and a lower level
 * keeps the modules large enough to scan from across a table.
 */
fun invitationQr(code: String): BitMatrix = QRCodeWriter().encode(
    code,
    BarcodeFormat.QR_CODE,
    0,
    0,
    mapOf(EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M, EncodeHintType.MARGIN to QR_QUIET_ZONE),
)

private const val QR_QUIET_ZONE = 4
