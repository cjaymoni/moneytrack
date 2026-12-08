-- moneytrack device schema, revision 5: how far this device has read each shared-ledger slot.
--
-- A shared ledger is a folder of slots, one per device, each holding that device's numbered
-- log of what it sent (docs/PLAN.md, "Transport"). This device remembers, per slot, its own
-- included, which start of that slot's log it read and the last entry it applied, so the
-- next sync starts after it instead of from the top. Applying an entry twice changes
-- nothing, so a lost row costs a re-read; but a kept row is also how a slot rolled back to
-- an older copy is noticed, so rows are only ever replaced by what a sync reports. A restore
-- empties the table (crates/store/src/backup.rs), since the positions describe the ledger as
-- it was before, and the next sync reads every slot from the top.

CREATE TABLE sync_positions (
    -- The slot's name in the shared folder (a Drive file id).
    slot             TEXT NOT NULL PRIMARY KEY CHECK (length(slot) BETWEEN 1 AND 256),
    -- Which start of the slot's log: a random UUID drawn when its device started it.
    epoch            TEXT NOT NULL CHECK (length(epoch) = 36),
    -- The last entry of that log applied here; 0 for none.
    applied_through  INTEGER NOT NULL CHECK (applied_through >= 0)
) STRICT;

PRAGMA user_version = 5;
