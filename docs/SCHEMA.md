# Schema

Companion to [ARCHITECTURE.md](ARCHITECTURE.md). Written 2026-11-10, revision 1; revised
2026-12-02 when the server and its Postgres schema were removed
([decisions/0004-no-server.md](decisions/0004-no-server.md)), and again the same day for
revision 2, statement import on the device; revision 3 (2026-12-05) renames planned rows
and starter categories to the ids every device gives them; revision 4 (2026-12-05) has an
adjustment keep the count it settles; revision 5 (2026-12-06) keeps how far each shared-ledger
slot was read, and revision 6 (2026-12-06) the shared ledger a device belongs to. Describes the two places the
shape of the data is written down and how they are kept in agreement:

| Where | File | Holds |
|---|---|---|
| Rust | `crates/core/src/model.rs`, `enums.rs`, `money.rs`, `ids.rs` | the types every rule reads |
| Device | `db/sqlite/0001_init.sql`, `0002_import.sql`, `0003_shared_ids.sql`, `0004_counts.sql`, `0005_sync_positions.sql`, `0006_shared_ledger.sql` | SQLite on the phone or the Mac, one encrypted database per person per device |

Drawn out in [SCHEMA-DIAGRAM.md](SCHEMA-DIAGRAM.md).

Nothing in the compiler connects them, so `crates/core/tests/schema_agreement.rs` does. It
reads the SQL file and fails if an enum variant or a currency has no matching `CHECK`
constraint, if a floating-point or stored-balance column appears, if there is anywhere to put
a raw message or statement line, or if a tracked table has lost its change-tracking columns.

## Conventions

**Money** is an `INTEGER` of minor units in an `*_minor` column, beside a
three-letter currency column constrained to the registry in `money.rs`. There is no
`NUMERIC`, `REAL` or `DOUBLE PRECISION` in the schema, and `clippy::float_arithmetic` is
denied across the workspace. A transaction keeps the currency it happened in for ever;
conversion is a presentation concern using the rate for that transaction's own date.

Amounts are capped at 10^15 minor units. Not a currency limit — a guard: `i64` reaches 92
quadrillion, and one row near that ceiling makes every balance walk over its account return
`Overflow` with nothing in the error to say which row caused it.

**Amounts are never negative.** `direction` is `in` or `out` and carries the sign.
`Transaction::signed_amount` is the only place the two are combined.

**Ids** are UUIDv7: time-ordered, so appending stays index-friendly, and generated on
whichever device created the row. SQLite stores them as the canonical hyphenated `TEXT`
with a shape check.

**Instants** are UTC, `INTEGER` milliseconds since the epoch, bounded to 1900–2200.
**Dates** — the ones that are genuinely a calendar day, like `starts_on` — are `TEXT`
validated with `date()`, which refuses both `abcd-ef-gh` and the 31st of February.

**Text** is trimmed, then measured in characters, against the same limit in both places
(`check_text` in the core, `length(trim(…))` in SQL). Two different answers to "is this name
valid" is how a row the core accepted becomes unwritable.

**Serialised**, instants are RFC 3339 and dates are `YYYY-MM-DD`, as they cross the FFI and as
a backup file will carry them. That is a commitment, not a dependency's default, and
`crates/core/tests/wire.rs` pins it.

**Deletes are soft.** Every tracked table has `deleted_at`, so a deletion can be undone, and
so a later sync between a person's devices could tell a deleted row from one never seen.

Every SQLite table is `STRICT`, which is what refuses `20.50` in an amount column.

## Tables

`accounts` · `categories` · `category_rules` · `recurring` · `transactions` · `budgets` ·
`attachments` are the person's ledger. They carry `dirty` and `server_seq` from the days when
they were to sync with the server. Nothing reads either column now; they are kept so a later
sync between a person's own devices, through a file they hold, has them to work from, and
removing them would be its own change. `fx_rates` is reference data, not ledger data.

Also on the device:

- `inbox_items` — parsed-but-unconfirmed candidates, from an SMS, a CSV or OFX statement, or
  a receipt, waiting for the person to accept, merge or reject them. Statement lines used to
  wait on the server instead ([decisions/0003-server-inbox.md](decisions/0003-server-inbox.md),
  superseded); this table always accepted `csv` and `ofx` as well. A unique `fingerprint`
  means a re-imported statement offers only the lines not seen before, and a rejected line
  stays rejected. A statement line carries the `import_id` it arrived in and its `line_no` in
  the file; both are required for `csv` and `ofx` and absent otherwise, as is an `account_id`
  for a statement line, and the schema checks each pairing.
- `import_mappings` — the CSV column mapping last used for each account, as a JSON object of
  at most 4096 characters, so the next statement from the same bank starts from it. Saved only
  by an import that staged at least one line.
  **There is no column for a message body or a statement line.**
  An SMS is parsed in memory and the text discarded; what is kept is the parsed fields, the
  allow-listed sender and the fingerprint. The Play exception for SMS-based money management
  forbids holding non-financial or personal SMS history, and a schema with nowhere to put it
  cannot drift into holding it.
- `sms_senders` — the allow-list the receiver checks *before* reading a body into memory.
- `unparsed_counts` — a tally per sender per day of allow-listed messages no pattern claimed.
  `pack_version` is `0`, not `NULL`, when no pack is installed: a `STRICT` table makes every
  primary-key column `NOT NULL`, so a nullable one would throw on exactly the messages that
  arrive before the first pack lands — the ones this tally exists to catch.
- `sync_state` — the device id every row is stamped with, plus watermarks a later sync would
  resume from. Only the device id is used today.
- `sync_positions` — for a shared ledger, which start (epoch) of each slot's log this device
  read and the last entry it applied, its own slot included, so a sync starts after it and
  notices a slot put back to an older copy. A restore empties it, and the next sync reads
  every slot from the top. Revision 5.
- `shared_ledger` — one row or none: the shared ledger this device joined from an
  invitation, its folder, every slot in it, the slot this device claimed, and the key the
  slots are sealed under. A backup is written without its row, so the key never leaves the
  device in one, and a restore leaves the device's own row as it was. Revision 6.
- `settings` — local preferences that are not ledger data. Nothing uses it yet. Light or
  dark is not kept here, whatever the comment in `0001_init.sql` says: it has to apply before
  the ledger opens, the "would not open" screen included, so Android keeps it in the app's
  own preferences file.

## The decisions worth knowing about

**A row's currency is pinned to its account's** by a composite foreign key, `FOREIGN KEY (account_id,
currency) REFERENCES accounts (id, currency)`.
A USD row in a GHS account would make the balance walk either fail for that account for ever
or sum two currencies — and since balances are derived, there is no stored copy to notice the
difference.

**Transfers are two rows, not a direction.** There is no `transfer` value in the `direction`
check. A transfer is an `out` leg and an `in` leg sharing a `transfer_id`, which the balance
walk nets. A leg may not carry a category, enforced by a `CHECK`. *What the database cannot
enforce* — exactly two legs, opposite directions, same amount, same instant — lives in
`validate_transfer_pair`, because no SQL constraint counts rows sharing a column at write
time. Cross-currency transfers are refused there:
netting two legs of different currencies has no meaning without a rate, and inventing one
would put an invented number into the walk.

**A category matches its row's direction.** Money in is filed under an income category and
money out under spending; `Direction::category_kind` says which, and the store refuses
anything else when it records or refiles a row. The same holds for plans: a budget may only
cap a spending category, and a repeating series is filed under a category of its own
direction's kind. It is enforced in the store, not in SQL, because the kind lives on another
table.

**A repeating series is reckoned at a fixed zone, spelled one way everywhere.** The core
carries no zone database, so a series stores `Africa/Accra` or a fixed
offset like `UTC+01:00` (`mt_core::zone::series_zone_name`), taken from where its maker was,
and every client generates its rows at that offset, never at wherever the generating device
is now. A series therefore lands on the same days whichever device generates its rows, and
after a backup is restored somewhere else.
For Ghana that is exact; in a zone with daylight saving a row can land on the neighbouring
day for part of the year, and a zone database is the fix when someone there needs it.

**One level of category nesting.** SQL can refuse self-parenting; it cannot refuse a
grandparent chain without recursion, so `Category::validate_under` carries that.

**No stored balances.** Account balances come from the walk in `mt-core`. The prior art keeps
a denormalised balance column and ships a cron command to repair it when it drifts; that is a
warning, not a pattern.

**`external_id` is unique per account.** A re-imported statement does not create a second copy
of every row. Per *account*, because two banks can easily use the same reference format.

**Budgets may not overlap, rather than being unique.** "Am I over budget" has exactly one
answer, *and* next year's cap can be set while this year's is still live. A plain unique key
would force you to delete the cap last quarter's verdict was measured against in order to
raise it. SQLite has no exclusion constraint, so the rule is enforced by
`Budget::validate_against` before the insert, with a unique index catching exact duplicates.

**Attachment paths are relative and cannot climb.** Absolute paths, `..` segments, backslashes
and padding are refused in the schema and in `check_relative_path`. The value is joined to a
directory the app owns, and may one day arrive in a backup made on another device.

**FX rates are scaled integers**: `rate = rate_e8 / 100_000_000`. A rate the person types in
carries origin `user`; the `server` origin is kept for rates that might ship with a rule pack,
and none do yet.

## Running the checks

```sh
cargo test -p mt-core                     # types, validation, wire format, schema agreement
db/tests/sqlite_constraints.sh            # device schema, needs sqlite3
```

## Still open

- **Migrations.** The schema is at revision 4. `crates/store` reads `PRAGMA user_version`,
  applies every later revision in one transaction, and refuses a file written by a later build
  rather than opening it blind; a restored backup is brought up the same way first. Revision 3
  changes no table: it gives planned rows and starter categories written before it the ids
  every device now gives them, a step SQL cannot do, so `crates/store/src/rekey.rs` runs it in
  the same transaction. Starters are recognised by how they were seeded (together, first, at
  the top level, in the list's order), so a renamed one is still found; a ledger whose first
  categories do not have that shape is left alone. The steps from 1 to 2 and from 2 to 3 are
  tested on files holding rows (`crates/store/tests/planned.rs`, `starter_ids.rs`), the
  latter on a restored backup too. Revision 4 adds `transactions.counted_minor`: what was
  counted, on an adjustment and nothing else. The adjustment's `direction` and
  `amount_minor` are derived from it on each device and never stamped
  (`crates/store/src/counts.rs`), so two counts of one wallet correct it once. Its Rust step
  fills in the count for adjustments already written as the balance each left, so no balance
  moves; a row booked at the very instant of a count now walks before it, and that count
  reads the balance after both (`crates/store/tests/count_sync.rs`).
- **Attachment blobs.** The `attachments` table holds metadata. Whether the bytes go into a
  backup, and how, is not decided.
- **Cross-currency transfers.** Refused for now. Supporting them means storing both legs'
  amounts and the rate that connects them, which is a schema change, not a validation change.
