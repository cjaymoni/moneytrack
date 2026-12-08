package gh.moneytrack.app.sharing

import gh.moneytrack.app.settings.SettingStore
import gh.moneytrack.app.ui.logFailure
import java.time.Instant

/** When the last sync ended, and what it did in plain sentences. */
data class LastSync(val at: Instant, val said: List<String>)

/**
 * What the app keeps about the shared ledger beside the ledger itself, in the preferences
 * file: which folder's files were picked in Google's Picker on this phone, and how the last
 * sync went. Nothing secret: the key and the slots live in the encrypted ledger.
 */
class SharingRecords(private val store: SettingStore) {
    /** Whether every slot of [folder] was picked on this phone, or this phone made them. */
    fun isPicked(folder: String): Boolean = store.read(PICKED_FOLDER_KEY) == folder

    /** Remembers that [folder]'s slots are reachable from this phone. */
    fun markPicked(folder: String) = synchronized(WRITING) { store.write(PICKED_FOLDER_KEY, folder) }

    /** This phone can no longer reach the files: automatic syncs stop until they are picked again. */
    fun forgetPicked() = synchronized(WRITING) { store.remove(PICKED_FOLDER_KEY) }

    /** The last sync, or null if none has ended since joining. */
    fun lastSync(): LastSync? {
        val at = store.read(LAST_SYNC_AT_KEY) ?: return null
        val millis = at.toLongOrNull() ?: return null.also {
            logFailure("read when the last sync ended", IllegalStateException("unreadable “$at”"))
        }
        val said = store.read(LAST_SYNC_SAID_KEY)?.split(LINE_BREAK)?.filter(String::isNotEmpty).orEmpty()
        return LastSync(Instant.ofEpochMilli(millis), said)
    }

    /**
     * Keeps [last] as the last sync of [folder], unless that folder's files are no longer
     * picked: a sync still running when the phone is erased, or when Drive refused the files,
     * ends after its records were cleared and must not write them back.
     *
     * @return whether [last] was kept.
     */
    fun recordSync(folder: String, last: LastSync): Boolean {
        synchronized(WRITING) {
            if (!isPicked(folder)) return false
            store.write(LAST_SYNC_AT_KEY, last.at.toEpochMilli().toString())
            store.write(LAST_SYNC_SAID_KEY, last.said.joinToString(LINE_BREAK))
            return true
        }
    }

    /** Forgets everything here, on leaving the shared ledger or erasing the phone. */
    fun forget() = synchronized(WRITING) { KEYS.forEach(store::remove) }

    companion object {
        const val PICKED_FOLDER_KEY = "shared_ledger_picked_folder"
        const val LAST_SYNC_AT_KEY = "shared_ledger_last_sync_at"
        const val LAST_SYNC_SAID_KEY = "shared_ledger_last_sync_said"

        /** Every key this keeps, for erasing. */
        val KEYS = listOf(PICKED_FOLDER_KEY, LAST_SYNC_AT_KEY, LAST_SYNC_SAID_KEY)

        /**
         * Held for every write, across every instance: erase makes its own, and a sync
         * checking its pick must not record between the check and an erase's forget. One
         * lock for the whole process, so instances over other stores wait on it too; the
         * writes are few and quick.
         */
        private val WRITING = Any()

        /** No sentence this app writes holds one, so it separates them. */
        private const val LINE_BREAK = "\n"
    }
}
