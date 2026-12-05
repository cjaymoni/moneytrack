-- moneytrack device schema, revision 2: statement import on the device.
--
-- Statement lines used to wait for review on the server. With no server they wait here, in
-- the inbox this schema already had (docs/decisions/0004-no-server.md). A statement line
-- needs three things an SMS candidate does not, and this revision adds them.
--
-- Columns are added rather than the table rebuilt. SQLite checks a column's CHECK against
-- the rows already there when it is added, and every existing row is an SMS or receipt
-- candidate with NULL in both new columns, which passes.

-- One per import. A row accepted from a statement carries it in its source_ref
-- (`import:<id>:<line>`), which is how the duplicate check knows not to offer one line of a
-- statement as a copy of another line of the same statement: two identical fares on one
-- statement are two fares, and the fingerprint has already told them apart.
ALTER TABLE inbox_items ADD COLUMN import_id TEXT
    CHECK (import_id IS NULL OR (length(import_id) = 36 AND import_id NOT GLOB '*[^0-9a-f-]*'))
    CHECK ((source IN ('csv', 'ofx')) = (import_id IS NOT NULL));

-- Where the line was in its file, so the person can find it there. A statement line always
-- has one, and nothing else does.
ALTER TABLE inbox_items ADD COLUMN line_no INTEGER
    CHECK (line_no IS NULL OR line_no >= 1)
    CHECK ((source IN ('csv', 'ofx')) = (line_no IS NOT NULL))
    -- A statement goes into the one account the person chose for it. Accounts are archived,
    -- never deleted, so the foreign key's SET NULL never fires; if a delete is ever added,
    -- this makes it fail loudly rather than leave a line that belongs nowhere.
    CHECK (source NOT IN ('csv', 'ofx') OR account_id IS NOT NULL);

-- "Which lines of this import have already been settled as which row?"
CREATE INDEX inbox_items_import ON inbox_items (import_id) WHERE import_id IS NOT NULL;

-- Which column of an account's CSV statements holds what, kept so the person says it once.
-- The shape is mt-core's `ingest::csv::Mapping`, serialised as JSON; it is validated there on
-- every read, so a mapping this build cannot use is refused rather than half-applied. Never
-- synced: it describes how one device was told to read a file.
CREATE TABLE import_mappings (
    account_id  TEXT NOT NULL PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    mapping     TEXT NOT NULL CHECK (json_valid(mapping) AND json_type(mapping) = 'object'
                                     AND length(mapping) <= 4096),
    updated_at  INTEGER NOT NULL CHECK (updated_at BETWEEN -2208988800000 AND 7258118400000)
) STRICT;

PRAGMA user_version = 2;
