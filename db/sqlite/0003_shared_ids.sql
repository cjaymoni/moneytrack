-- moneytrack device schema, revision 3: rows every device makes get ids every device agrees on.
--
-- No table changes. Two kinds of row are made by each device rather than by one: a series'
-- planned rows, and the starting categories. Both used to get random ids, so two devices
-- would each hold their own copy of every payment and every starter. Now a planned row's id
-- comes from its series and its date (mt_core::recurrence::planned_row_id), and a starter's
-- from its key (mt_core::starters::starter_id), the same on every device.
--
-- The rows already written keep their meaning but need the new ids, and SQL cannot compute
-- them: crates/store/src/rekey.rs does that in Rust, in this same transaction, right after
-- this script runs.

PRAGMA user_version = 3;
