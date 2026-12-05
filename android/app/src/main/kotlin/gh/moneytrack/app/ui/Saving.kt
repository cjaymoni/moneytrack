package gh.moneytrack.app.ui

import android.content.ActivityNotFoundException
import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import androidx.activity.result.ActivityResultLauncher
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CancellationException

/** Where a made file is written: the system save dialog's answer, behind an interface for tests. */
interface SaveTarget {
    /** Copies [from] to the chosen place. */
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

/**
 * Writes to the file the save dialog created at [uri]. A write that fails leaves an empty
 * or partial file the person named, so it is removed rather than left to be mistaken for
 * a whole one. [what] names the file in the log: "a backup", "a report".
 */
fun savingTo(resolver: ContentResolver, uri: Uri, what: String): SaveTarget = object : SaveTarget {
    override suspend fun write(from: File) {
        // Opening with "wt" is what empties a file the person chose to overwrite. Until then
        // it is still theirs, so a failure to open removes it only if it was empty already.
        var isOpened = false
        try {
            val stream = resolver.openOutputStream(uri, "wt") ?: throw IOException("the provider gave no stream to save to")
            isOpened = true
            stream.use { output -> from.inputStream().use { it.copyTo(output) } }
        } catch (failure: Exception) {
            if (failure !is CancellationException) {
                if (isOpened) discard() else discardIfEmpty()
            }
            throw failure
        }
    }

    override suspend fun discardIfEmpty() {
        val size = try {
            resolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { found ->
                val column = found.getColumnIndex(OpenableColumns.SIZE)
                if (found.moveToFirst() && column >= 0 && !found.isNull(column)) found.getLong(column) else null
            }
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
            if (!DocumentsContract.deleteDocument(resolver, uri)) {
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
