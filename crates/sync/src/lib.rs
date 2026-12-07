//! Merging one ledger edited on several devices.
//!
//! Each device keeps its own copy of the ledger and sends the others the rows it changed
//! (phase C in `docs/PLAN.md`). When a row arrives that this device also has, one copy has
//! to win, and every device must pick the same one or the copies drift apart for good.
//! This crate is that choice, kept pure so it is tested without a database or a network.
//!
//! The rule is last write wins, per row. A deletion is a write like any other: a deleted
//! row keeps its id and gains `deleted_at`, so a delete that is newer than an edit wins, and
//! an edit that is newer than a delete brings the row back. The rules for rows two people
//! routinely edit at once — a series' planned rows, counting an account, statements,
//! moving a deleted category's rows — build on this one and come in their own modules.

#![forbid(unsafe_code)]

pub mod claim;
pub mod invite;
pub mod log;
pub mod row;
pub mod seal;
pub mod transport;
pub mod version;
pub mod words;
