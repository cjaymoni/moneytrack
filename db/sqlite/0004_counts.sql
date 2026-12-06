-- moneytrack device schema, revision 4: an adjustment records the count it settles.
--
-- A count used to be stored only as the gap it closed: "-20". Two devices counting one
-- wallet before they synced would each write a gap, and the wallet would be corrected
-- twice. Now an adjustment keeps what was counted, and its direction and amount are worked
-- out on each device from the rows before it (mt_core::ledger::settle_counts), so two counts
-- of one wallet settle it once, and a row dated before a count is absorbed by it.
--
-- NULL on every other row. Filled in for the adjustments already written by
-- crates/store/src/counts.rs, in this same transaction, right after this script runs: each
-- gets the balance it left the account at, so no balance moves.

ALTER TABLE transactions ADD COLUMN counted_minor INTEGER
    CHECK (counted_minor IS NULL
           OR (source = 'adjustment'
               AND counted_minor BETWEEN -1000000000000000 AND 1000000000000000));

-- What every write that can move a balance reads first: which accounts have a count.
CREATE INDEX transactions_counts ON transactions (account_id)
    WHERE counted_minor IS NOT NULL AND deleted_at IS NULL;

PRAGMA user_version = 4;
