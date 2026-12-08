package gh.moneytrack.app.sharing

import gh.moneytrack.app.settings.SettingStore
import kotlinx.coroutines.CompletableDeferred
import uniffi.mt_ffi.SharedLedgerDto
import uniffi.mt_ffi.SyncReportDto

/** A preferences file in memory. */
class MapStore(val values: MutableMap<String, String> = mutableMapOf()) : SettingStore {
    override fun read(key: String): String? = values[key]

    override fun write(key: String, value: String) {
        values[key] = value
    }

    override fun remove(key: String) {
        values.remove(key)
    }
}

/** A shared ledger as Rust describes one. */
fun sharedLedger(folder: String = "folder-1", slotIds: List<String> = listOf("slot-a", "slot-b"), ownSlot: String? = null) =
    SharedLedgerDto(folder = folder, slots = slotIds.size.toUInt(), slotIds = slotIds, ownSlot = ownSlot)

/** A sync report, nothing done unless said. */
fun report(
    pushed: UInt = 0u,
    received: UInt = 0u,
    overwritten: UInt = 0u,
    restarted: Boolean = false,
    blocked: uniffi.mt_ffi.PushBlocked? = null,
    stalls: List<uniffi.mt_ffi.SyncStall> = emptyList(),
) = SyncReportDto(pushed, received, overwritten, restarted, blocked, stalls)

/**
 * The ledger's sharing calls without Drive: a shared ledger in memory, failures on request,
 * and a record of what was asked with which token.
 */
class FakeCalls(var shared: SharedLedgerDto? = null) : SharingCalls {
    /** Thrown by the next call that reaches it, then cleared. */
    var failNext: Exception? = null

    /** Thrown by the next sync, then cleared: a sync reads the shared ledger first, so [failNext] would hit that. */
    var failSync: Exception? = null

    /** When set, a sync waits for it before answering. */
    var syncGate: CompletableDeferred<Unit>? = null

    /**
     * Run by every sync just before it answers: what happens on the phone while Drive is busy.
     * For something that has to wait on the test, use [syncGate].
     */
    var duringSync: (() -> Unit)? = null

    var syncReport: SyncReportDto = report()
    val tokensUsed = mutableListOf<String>()
    val sharedWith = mutableListOf<String>()
    var syncs = 0
    var joinedWith: String? = null
    var joinedSealed: Pair<ByteArray, String>? = null
    var left = false
    var code = "MT1-invitation-code"
    var sealed = SealedInvitation(byteArrayOf(1, 2, 3), "apple banana cherry delta echo fox")
    var founded: SharedLedgerDto = sharedLedger()

    private fun failIfAsked() {
        failNext?.let {
            failNext = null
            throw it
        }
    }

    override suspend fun shared(): SharedLedgerDto? {
        failIfAsked()
        return shared
    }

    override suspend fun found(accessToken: String): SharedLedgerDto {
        failIfAsked()
        tokensUsed += accessToken
        shared = founded
        return founded
    }

    override suspend fun invitationCode(): String {
        failIfAsked()
        return code
    }

    override suspend fun sealInvitation(): SealedInvitation {
        failIfAsked()
        return sealed
    }

    override suspend fun join(code: String): SharedLedgerDto {
        failIfAsked()
        joinedWith = code
        shared = founded
        return founded
    }

    override suspend fun joinSealed(sealed: ByteArray, passphrase: String): SharedLedgerDto {
        failIfAsked()
        joinedSealed = sealed to passphrase
        shared = founded
        return founded
    }

    override suspend fun leave() {
        failIfAsked()
        left = true
        shared = null
    }

    override suspend fun share(accessToken: String, email: String) {
        failIfAsked()
        tokensUsed += accessToken
        sharedWith += email
    }

    override suspend fun sync(accessToken: String): SyncReportDto {
        syncGate?.await()
        syncs += 1
        failSync?.let {
            failSync = null
            throw it
        }
        tokensUsed += accessToken
        duringSync?.invoke()
        return syncReport
    }
}

/**
 * Google's sign-in without Google. Grants "token-1" until Drive refuses it: asked with that
 * token as refused, it grants "token-2", and so on, as Google does once a dead token is
 * cleared. [answer] or [silently] override what it says, interactively or not.
 */
class FakeAccess(
    var answer: TokenResult? = null,
    var silently: TokenResult? = null,
) : GoogleAccess {
    val asked = mutableListOf<Boolean>()
    val refused = mutableListOf<String?>()
    private var generation = 1

    override suspend fun accessToken(isInteractive: Boolean, refusedToken: String?): TokenResult {
        asked += isInteractive
        refused += refusedToken
        if (refusedToken == "token-$generation") generation += 1
        val overridden = if (isInteractive) answer else silently ?: answer
        return overridden ?: TokenResult.Granted("token-$generation")
    }
}
