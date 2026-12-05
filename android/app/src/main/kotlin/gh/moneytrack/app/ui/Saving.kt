package gh.moneytrack.app.ui

import android.content.ActivityNotFoundException
import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import androidx.activity.result.ActivityResultLauncher
import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.util.UUID
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** Where a made file is written: the system save dialog's answer, behind an interface for tests. */
interface SaveTarget {
    /**
     * Copies [from] to the chosen place. On failure, including cancellation, removal is
     * attempted if the file was opened (and so emptied), otherwise only if it was already
     * empty. A refused removal is logged; the original failure is always the one rethrown.
     */
    suspend fun write(from: File)

    /**
     * Removes the file the save dialog made, when there is nothing to write into it, so an
     * empty file is never left looking like a real one. A refusal is logged, not thrown.
     */
    suspend fun discard()

    /**
     * Like [discard], for when nothing was written: removes the file only if it is empty.
     * The save dialog lets a person pick an existing file to overwrite, and until something
     * is written that file is still theirs, untouched.
     *
     * A provider that will not say the size keeps the file. Some (Google Drive among them,
     * unconfirmed) may not report a just-made empty file's size, which leaves an empty file
     * behind; that is the safe way round, and must not be "fixed" into removing unknowns.
     */
    suspend fun discardIfEmpty()
}

/**
 * Whether a file the app never wrote to may be removed: only when it is known to be empty.
 * A size the provider will not say is treated as a file to keep.
 */
fun isSafeToRemoveUnwritten(sizeInBytes: Long?): Boolean = sizeInBytes == 0L

/** The file the save dialog made, as the three things saving does with it. */
internal interface SavedDocument {
    /** Opens it for writing, emptying it; null if the provider gives no stream. */
    fun openEmptied(): OutputStream?

    /** Its size in bytes, or null if the provider will not say. */
    fun sizeInBytes(): Long?

    /** Removes it; false if the provider kept it. */
    fun delete(): Boolean
}

/**
 * Writes to the file the save dialog created at [uri]. [what] names the file in the log:
 * "a backup", "a report".
 */
fun savingTo(resolver: ContentResolver, uri: Uri, what: String): SaveTarget = savingWith(
    object : SavedDocument {
        override fun openEmptied(): OutputStream? = resolver.openOutputStream(uri, "wt")

        override fun sizeInBytes(): Long? =
            resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { found ->
                val column = found.getColumnIndex(OpenableColumns.SIZE)
                if (found.moveToFirst() && column >= 0 && !found.isNull(column)) found.getLong(column) else null
            }

        override fun delete(): Boolean = DocumentsContract.deleteDocument(resolver, uri)
    },
    what,
)

/**
 * Saving into [document]. A write that fails after the file was opened, and so emptied,
 * leaves an empty or partial file the person named; it is removed rather than left to be
 * mistaken for a whole one. A failure before that leaves a file the person may have picked
 * to overwrite, still whole and still theirs, so it is removed only if it was empty.
 *
 * Opening empties the file on a provider that writes in place, as this phone's storage
 * does. A provider that uploads on close (Google Drive, probably) may still hold the old
 * file when a write fails part way, and removing it then loses that too. The person asked
 * for it to be replaced, so this is accepted, and said here so it is a choice, not a slip.
 */
internal fun savingWith(document: SavedDocument, what: String): SaveTarget = object : SaveTarget {
    override suspend fun write(from: File) {
        var isOpened = false
        try {
            val stream = document.openEmptied() ?: throw IOException("the provider gave no stream to save to")
            isOpened = true
            stream.use { output -> from.inputStream().use { it.copyTo(output) } }
        } catch (failure: Exception) {
            // Cancelled or not, a file opened is emptied or part written: it goes. Not
            // cancellable, so a cancelled caller still gets it done even if a removal ever
            // comes to suspend. Today's copy blocks and never sees a cancellation; this
            // guards a cancellable one.
            withContext(NonCancellable) { if (isOpened) discard() else discardIfEmpty() }
            throw failure
        }
    }

    override suspend fun discardIfEmpty() {
        val size = try {
            document.sizeInBytes()
        } catch (refused: Exception) {
            logFailure("ask the size of $what that was not saved", refused)
            null
        }
        if (isSafeToRemoveUnwritten(size)) {
            discard()
        } else {
            logNote("leave $what that was not saved", if (size == null) "kept, size unknown" else "kept, it holds $size bytes")
        }
    }

    override suspend fun discard() {
        try {
            if (!document.delete()) {
                logFailure("remove $what that was not saved", IllegalStateException("the provider kept it"))
            }
        } catch (refused: Exception) {
            // Whatever stopped the save is the failure reported; this only explains a leftover file.
            logFailure("remove $what that was not saved", refused)
        }
    }
}

/**
 * A folder under the app's cache where a made file waits between being written and the
 * system save dialog copying it out. A file here lives only as long as one flow; [sweep]
 * removes any left by a process that died mid-flow. [what] names the files in the log.
 */
class ScratchFolder(private val folder: File, private val what: String) {
    /** A fresh path in the folder, made if need be. Nothing is at it yet. */
    fun fresh(purpose: String, extension: String): File {
        check(folder.isDirectory || folder.mkdirs()) { "could not make the $what scratch folder" }
        return folder.resolve("$purpose-${UUID.randomUUID()}.$extension")
    }

    /** Removes everything in the folder. */
    fun sweep() {
        folder.listFiles()?.forEach(::remove)
    }

    /** Removes [file], logging a refusal: a leftover is only space, not a wrong answer. */
    fun remove(file: File) {
        if (file.exists() && !file.delete()) logFailure("remove a $what scratch file", IllegalStateException(file.name))
    }
}

/** Said when the phone has no app to show the system's save or open dialog. */
const val NO_FILE_PICKER = "This phone has no app for choosing where files go. Install or turn on a Files app, then try again."

/**
 * Opens a system file dialog, or calls [onMissing] if the phone has none to open: some
 * cut-down and managed phones ship without one, and an unhandled launch would crash.
 */
fun <I> ActivityResultLauncher<I>.launchOr(input: I, onMissing: () -> Unit) {
    try {
        launch(input)
    } catch (missing: ActivityNotFoundException) {
        logFailure("open the system file dialog", missing)
        onMissing()
    }
}
