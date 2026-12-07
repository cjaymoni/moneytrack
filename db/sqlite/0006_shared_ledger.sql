-- moneytrack device schema, revision 6: the shared ledger this device belongs to.
--
-- A device joins a shared ledger from an invitation (crates/sync/src/invite.rs): the Drive
-- folder, every slot in it, and the key the slots are sealed under. It keeps them here, with
-- the slot it claimed, so a sync after a relaunch knows where to read and write without being
-- invited again. One row or none: a device is in one shared ledger at a time.
--
-- The key sits in the ledger file, which is itself encrypted under a key the platform's
-- keystore holds. It never leaves in a backup: a backup is written without this table's row
-- (crates/store/src/backup.rs), and a restore leaves this device's row as it was, as it does
-- `sync_state`. A device restored from a backup is invited again.

CREATE TABLE shared_ledger (
    id          INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    -- The shared folder's id (a Drive folder id).
    folder      TEXT NOT NULL CHECK (length(folder) BETWEEN 1 AND 256),
    -- Every slot in the folder, as a JSON array of ids, in the invitation's order.
    slots       TEXT NOT NULL CHECK (json_valid(slots) AND json_type(slots) = 'array'),
    -- The slot this device claimed and writes; NULL until it has claimed one. One of `slots`,
    -- which the store checks.
    own_slot    TEXT CHECK (own_slot IS NULL OR length(own_slot) BETWEEN 1 AND 256),
    -- The ledger key the slots are sealed under.
    ledger_key  BLOB NOT NULL CHECK (length(ledger_key) = 32),
    -- When this device joined, in milliseconds since the epoch.
    joined_at   INTEGER NOT NULL CHECK (joined_at >= 0)
) STRICT;

PRAGMA user_version = 6;
