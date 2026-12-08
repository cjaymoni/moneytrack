package gh.moneytrack.app.sharing

import gh.moneytrack.core.Ledger
import uniffi.mt_ffi.SealedInvitationDto
import uniffi.mt_ffi.SharedLedgerDto
import uniffi.mt_ffi.SyncReportDto

/**
 * The ledger's shared-ledger calls, behind an interface for tests: founding, sharing and
 * syncing need Drive, which a test cannot reach. Each throws [uniffi.mt_ffi.ShareException]
 * as `crates/ffi/src/sharing.rs` documents.
 */
interface SharingCalls {
    /** The shared ledger this phone is in, or null. */
    suspend fun shared(): SharedLedgerDto?

    suspend fun found(accessToken: String): SharedLedgerDto

    suspend fun invitationCode(): String

    suspend fun sealInvitation(): SealedInvitation

    suspend fun join(code: String): SharedLedgerDto

    suspend fun joinSealed(sealed: ByteArray, passphrase: String): SharedLedgerDto

    suspend fun leave()

    suspend fun share(accessToken: String, email: String)

    suspend fun sync(accessToken: String): SyncReportDto

    companion object {
        /** The calls on [ledger]. */
        fun on(ledger: Ledger): SharingCalls = object : SharingCalls {
            override suspend fun shared() = ledger.sharedLedger()

            override suspend fun found(accessToken: String) = ledger.foundSharedLedger(accessToken)

            override suspend fun invitationCode() = ledger.invitationCode()

            override suspend fun sealInvitation() = SealedInvitation.of(ledger.sealInvitation())

            override suspend fun join(code: String) = ledger.joinSharedLedger(code)

            override suspend fun joinSealed(sealed: ByteArray, passphrase: String) =
                ledger.joinSealedSharedLedger(sealed, passphrase)

            override suspend fun leave() = ledger.leaveSharedLedger()

            override suspend fun share(accessToken: String, email: String) = ledger.shareSharedLedger(accessToken, email)

            override suspend fun sync(accessToken: String) = ledger.syncSharedLedger(accessToken)
        }
    }
}

/**
 * A sealed invitation, as the app keeps it: the passphrase stays out of [toString], which the
 * generated record would print and which might reach a log.
 */
class SealedInvitation(val sealed: ByteArray, val passphrase: String) {
    override fun toString() = "SealedInvitation(${sealed.size} bytes, passphrase hidden)"

    companion object {
        /** Wraps what Rust returned, straight away. */
        fun of(dto: SealedInvitationDto) = SealedInvitation(dto.sealed, dto.passphrase)
    }
}
