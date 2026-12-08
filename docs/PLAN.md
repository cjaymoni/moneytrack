# Personal income & spending tracker — plan

Drafted 2026-11-10, revised the same day after reading `algirdasc/expensave`. Revised twice on
2026-11-15: first when the UI decision was reversed — two native apps instead of one Flutter
tree, with the local database moved into Rust behind them — and then again when the web client
became the thing being built, because the app stores are a gate that cannot be opened yet.
Both reversals are argued on their own terms in
[decisions/0001-native-uis.md](decisions/0001-native-uis.md) and
[decisions/0002-web-first.md](decisions/0002-web-first.md).

**Revised again on 2026-12-02: there is no server.** The hosted server and the browser
client are retired, and the product is an Android app plus a Mac and iPhone app from one
SwiftUI codebase, each holding its own
encrypted ledger, with reports and backups saved where the person chooses — on the device or
in their own Google Drive. See [decisions/0004-no-server.md](decisions/0004-no-server.md).
The status below records what was built, including the server and the browser client that
have since been removed; their code is in git history.

Status: phase 0 is built and tested in `crates/core` — money, ids, enums, the row types, and
the five rules that turn rows into answers. Phase 1a is built too: `crates/store` runs the
SQLite schema and carries the change bus, `crates/ffi` publishes it over UniFFI, and both apps
open a real encrypted database and read a balance back out of Rust.

**The mobile apps are paused there.** The active line is the web client and the server under
it. Phase 2a is built: `crates/server` runs the Postgres schema, registers and signs people
in with Argon2id and opaque session cookies, and answers the accounts, transactions and
balance endpoints — every query scoped to a user, with tests that try to read and write
across the boundary and must fail. Phase 2b is built too: `web/` signs a person up, opens
accounts, records rows and shows the ledger through today into the forecast, with the
running balance walked by `mt-core` on the server. Phase 3 has begun with categories: a
starting set of eighteen at registration, one level of nesting, a chip picker in the entry
form, and refiling a row from the ledger. The breakdown is built too: `mt-core` groups a
month's rows by category on each side, transfers out, children rolled into their parent,
and the browser draws it from the shares the core works out. So is the outlook: each
account's projected walk read forward, its low, and the first row that runs it short, never
pooled across accounts. And budgets: a cap per category and currency, evaluated by
`mt-core` on the reader's today and again counting this period's expected rows, drawn as the
design's graded tiers, and changed from the current period on so the past keeps its caps.
And reconciliation: a person enters what an account actually holds, and `mt-core` works out
the one row that makes the ledger agree, recorded from the `adjustment` source and marked
"Counted". Phase 3 is complete.

Repeating rows are built too, ahead of phase 4 because the outlook was only as good as what
someone had typed: a series writes real expected rows a year ahead through `mt-core`'s
`recurrence::generate`, topped up lazily on every ledger read, and a due expected row is
confirmed with one tap. Editing a series in place — "change the rent from March" — is not
built yet; the core's scope rules for it are.

**Android resumed on 2026-11-28, ahead of phase 5**, by choice: the screens first, on the
ledger already on the device, with sync after. Phase 6a is built on Android: a Material 3
theme from the design tokens with Archivo bundled, the ledger (balance, a TODAY rule, the
running balance after every row walked by `mt-core`, expected rows for the next 45 days), a
full-screen entry that defaults the account and date and reads the amount in Rust, and
opening accounts. Categories followed: the starting set now lives in `mt-core`
(`starters::CATEGORIES`) so the server and a phone seed the same list, a phone seeds it on
first open, an entry can be filed with a chip — amount and category is a whole entry — and a
row is refiled from the ledger. Typing a label or counterparty runs the categorisation
ladder on the device's own rules and history (`Store::suggest_category`) and pre-selects the
category with a line saying why; a chip pressed by hand is never overridden. The browser's
entry form does not suggest yet, which is a parity gap the other way. Nothing on the phone
reaches the server yet, so a phone's ledger and the browser's are separate until phase 6b.
iOS has not caught up, which is a parity gap to close.

On 2026-11-29 the web's insights came to Android, the first of the web's later screens to
reach the phone (budgets and repeating rows next, then counting, categories and rules, then
home and settings; import and the inbox last, since SMS changes what the inbox is for):
spending by category, trends (months side by side, the picked month by day and by category,
balances ahead) and the forecast, as tabs behind a navigation bar. The figures are worked
out on the phone from its own ledger by the same `mt-core` calls the server makes, through
`mt_ffi::insights`, with the reader's zone handed over as a table built from `java.time` for
just the months on screen.
Budgets and repeating rows followed the same day, as two more places on the bar: a spending
limit per category or for everything (weekly, monthly or yearly, a change applying from the
current period on), and series that write a year of planned rows ahead, topped up on
opening, through `mt_ffi::plans` over new `mt-store` repositories. A planned row whose date
has come can now be marked as paid or received from the ledger, which closes the gap the
insights left. One gap remains: the Trends tab reads the whole ledger once per figure on
every write, all under the one connection lock; that is fine at today's sizes but must be
narrowed (the booked_at window pushed into SQL, or one read per refresh) before SMS import
multiplies the rows.

Then counting, categories and sorting: "Balance wrong? Correct it" under each balance writes
the one confirmed adjustment that makes the ledger agree with a count, with Undo; the
category list can be added to, renamed, and pruned with somewhere for the rows to go; and
Sort into categories files a payee's uncategorised rows at once and learns a rule for the
next ones. The web has no screen for writing rules by hand and neither does the phone: rules
are learned.

On 2026-12-02 phase A brought statement import and the review inbox onto the phone, with no
server. A CSV or OFX file picked through the system's file chooser is read by `mt-core`'s
`ingest` and staged by `mt-store` into `inbox_items` (schema revision 2 adds each line's
import and line number, and `import_mappings` keeps the CSV columns last used per account).
The column form starts from that saved mapping, or from a guess off the header row, and shows
how the first lines read before anything is imported. The inbox lists each line with the
category the ladder proposed, the ledger rows it might already be, and any line from another
file that looks like the same movement; "add all" takes only the lines with neither. Accepting
learns the payee's category the way sorting does; a line can instead be matched to the row
already there, or removed for good after a confirmation. Settings holds light or dark (kept
in the app's preferences, since it applies before the ledger opens), the category list, and
a line on where the money lives. The ledger's menu reaches import, the inbox, sorting and
Settings.

Phase 4 is built. `mt-core`'s `ingest` reads a CSV statement through a column mapping the
person sets once per account, and an OFX statement with no mapping at all; a line it cannot
read is listed back with its line number rather than guessed at. Each line is fingerprinted
so uploading the same statement again — or next month's overlapping one — offers only what is
new. Lines wait in an inbox on the server (`csv` and `ofx` only; see
[decisions/0003-server-inbox.md](decisions/0003-server-inbox.md)) with the category the
ladder proposed, and the duplicate check runs on every read of it, against what is in the
ledger by then. Accepting writes a stamped row; filing it somewhere new leaves a rule behind
for that payee; merging settles it as a row already there, confirming an expected one;
rejecting keeps it rejected.

## What it has to do

Run on Android, on a Mac and on iPhone, with nothing a person records leaving their
device unless they send it somewhere themselves. Take transactions four ways: typed by hand,
parsed from MoMo/bank SMS, imported from CSV/OFX statements, and scanned off receipts. Answer
four questions: where did the money go, am I over budget, what does next month look like, and
how much is in each account and currency. Let the person save those answers as a report, and
the whole ledger as a backup, on the device or in their own Google Drive.

There is no web client and no server. See
[decisions/0004-no-server.md](decisions/0004-no-server.md).

## Prior art

`algirdasc/expensave` (GPL-3.0, Symfony + Angular, actively maintained) solves a large part
of this and several of its design decisions are better than my first draft. Everything
marked **[expensave]** below is an idea taken from it and reimplemented in Rust — the code is
GPL-3.0, so nothing is copied verbatim, and the stacks differ anyway. This is firm now that the
plan is to publish: GPL code in a closed-source store app is both a licence breach and a known
conflict with Apple's terms. Ideas are free; files are not.

What it does *not* solve, and why we're still building: no SMS capture (it's a browser app,
a PWA cannot read SMS on Android), no budgets at all, and no currency field anywhere —
amounts are plain floats in one implicit currency.

## Shape

A Rust core and store, and native apps over them: Android in Jetpack Compose, and macOS
and iPhone from one SwiftUI codebase. No server.

Every rule and calculation lives in one Rust crate, `mt-core`. The apps compile it in through
UniFFI, along with `mt-store` — the SQLite database, its migrations and the queries behind
their screens. Each device keeps its own encrypted ledger and works with no connection at
all. A person's devices do not share a ledger; see Sync below.

Native apps rather than Flutter, and no browser client. The reasoning, the rejected
alternatives and the costs are in [ARCHITECTURE.md](ARCHITECTURE.md) and the decision records.
The short version: the design was already two designs, so one widget tree bought nothing; a
server costs money every month and makes us the keeper of other people's financial records;
and a browser-local ledger is one browser profile, where "clear site data" means "delete
everything I have ever recorded".

### Layout

- `crates/core/` — pure Rust, no I/O, no clock, no DB. Money, categorisation, balance walk,
  recurrence, dedup, budgets, parsers. Where every rule lives.
- `crates/store/` — SQLite, migrations, repositories, the screen queries, the change bus.
- `crates/ffi/` — the UniFFI surface, and nothing else.
- `android/` — Compose app, plus the Kotlin SMS broadcast receiver.
- `ios/` — the Swift package over the XCFramework, and the SwiftUI app with an iPhone and a
  Mac target sharing its views; the framework already carries the iPhone, simulator and macOS
  slices.
- `packs/` — versioned rule packs: SMS patterns and default categories, shipped inside the
  apps as data.

## Data model

The central idea, **[expensave]**: a transaction carries a `status` of `pending` or
`confirmed`, and future-dated pending rows *are* the forecast. The balance walk doesn't care
whether a row is in the past or the future — it sorts by date and accumulates. There is no
separate projection engine and no separate forecast screen; the same list and the same
running balance show history and outlook continuously.

- `accounts` — id, name, kind (cash | momo | bank | card), currency, opening_balance_minor
- `transactions` — id, account_id, direction (in | out | transfer), amount_minor, currency,
  booked_at (UTC), category_id, label, counterparty, note, status (pending | confirmed),
  source (manual | sms | csv | receipt | recurring | adjustment), source_ref, external_id,
  recurring_id, created_at, updated_at, deleted_at
- `transfers` — pairs two transaction rows so a move between accounts isn't counted as both
  income and spending
- `categories` — id, name, parent_id, kind (income | expense | uncategorised), icon
- `category_rules` — pattern, matched_field (label | counterparty | raw_text), category_id,
  priority. Data, not code. **[expensave, extended]** — theirs has no field selector and no
  priority; it iterates and takes the first hit.
- `recurring` — template plus cadence; **generates concrete pending transaction rows**
  forward rather than being evaluated on the fly **[expensave]**
- `budgets` — category_id, period, cap_minor, currency, starts_on
- `fx_rates` — pair, rate, as_of. Reporting only.
- `inbox_items` — parsed-but-unconfirmed candidates from SMS, CSV and receipts
- `attachments` — receipt images

Money is integer minor units plus an ISO currency code. Never a float — expensave's
`float $amount` with `round($x, 2)` patching the arithmetic is the thing not to copy. A
transaction keeps the currency it happened in forever; conversion happens at display time at
the rate for that date, so last year's numbers don't move when the cedi does. Timestamps UTC,
shown local.

Account balances are **derived from the transaction walk**, not stored. Expensave keeps a
denormalised balance column and ships a cron command to fix it when it drifts; that's a
warning, not a pattern. If performance ever demands a cached balance, update it inside the
same database transaction as the row that changed.

The schema is written down twice — the Rust types and `db/sqlite/0001_init.sql`, which is
the thing `crates/store` actually runs — and kept in agreement by a test rather than by care.
See [SCHEMA.md](SCHEMA.md).

### Recurrence editing

When a recurring template changes, the edit asks which instances it applies to:
`this | future | past | all` **[expensave]**. This is the detail that's usually got wrong,
and having it as an explicit prompt at edit time is the right answer.

### Sync

Not yet joined up: each device's ledger is its own. Phase C changes that, for two people
sharing one ledger and for one person's phone and Mac alike — to the sync, both are just two
devices.

**Built so far.** Which copy of a row wins (`mt_sync::version`), every edit stamped strictly
after the one before it, and the store's side of the exchange: the rows this device has not
sent, parents first and in batches; marking them sent only if they were not edited since; and
applying another device's rows all or none, references checked once the whole batch is in,
a series keeping each device's own progress. Planned rows are named by their series and
date and stamped when the series was made, by no device, so every device writes the same
ones and none sends them until someone edits one (`crates/store/tests/planned.rs`); rows
written before that were renamed to match by schema revision 3. Starter categories work the
same way: an id from the starter's key, an early stamp, no device, so every device seeds the
same rows and none sends an untouched one (`crates/store/tests/starter_ids.rs`). An unsent edit that loses to a newer one is
reported, not yet shown. Tested with two and three stores trading rows
(`crates/store/tests/syncing.rs`). The exchange through slots is built too, against a folder
in memory rather than Drive: each device keeps a numbered log of what it sent in its own slot
(`mt_sync::log`). A sync first applies every slot's entries past where it last stopped, its
own included, going round again so a slot waiting on a row another slot brings is applied in
the same sync; then it pushes the unsent rows as new entries in one write, marking them sent
only once the slot is written (`mt_sync::transport`, `crates/store/tests/transport.rs`).
Reading its own slot is how a device restored from a backup gets back what it sent after the
backup. Each log carries a random epoch: a device that finds its slot emptied, put back to an
older copy, or taken by another device starts a new log and sends everything it last wrote
again, and a reader that finds a slot holding fewer entries than it applied stops there until
that happens. A row a slot's device did not write, or one the schema refuses, stalls that
slot alone; a slot past 32 MiB is not read. Every slot is sealed under the ledger key
with XChaCha20-Poly1305, the slot's name bound in so a log copied into another slot does not
open there (`mt_sync::seal`), and each device's place in the other logs is kept between
launches with the epoch it belongs to (`sync_positions`, schema revision 5; a restore empties
it, and the next sync reads every slot from the top). A device's place in its own slot moves
only when a push lands, and one with no place saved — after a restore or a claim — starts its
log again, since it cannot tell what its slot is missing. It reads its own slot from the top
every sync, so an entry of its own it could not apply — waiting on a slot not read yet,
refused until a conflict is settled elsewhere — is tried again each time, and a new log
carries such entries over, first, as they were. Rows a backup's device had not sent
become the restoring device's writes, stamped a millisecond after their own last write — not
at the restore's time, so an edit made elsewhere after the backup still wins — and go out in
its log under its id. A device whose own slot is damaged still receives, and the sync says why
it sent nothing; it claims another slot to send again. Claiming a slot, carrying the key to a new device and keeping the
shared ledger on each device are built. Drive sits behind the `Slots` trait in `crates/drive`
(`mt-drive`): plain HTTPS calls to Drive's REST API with an access token the app's own Google
sign-in hands over, so neither app carries Drive code of its own. The apps reach all of it
through `mt_ffi::sharing`: found, invite, join, leave, share and sync, with the first sync
claiming a slot and a sync that finds its slot taken claiming another. Both apps have the
screens: Google sign-in for `drive.file`, founding and inviting by QR code or sealed file,
joining with Google's Picker opened in a web view (`shared/google-picker/picker.html`) to pick
every slot, and a sync when the app comes to the front, on request and 30 seconds after a
change. Still to confirm on real phones with a real account: that the Picker works inside a
web view under the `https://localhost` origin. Until the rules below exist, a batch that would make a
second row for one bank reference or one planned date, or a second live limit on the same
spending over overlapping dates, is refused whole as a conflict, naming the rows.

**Transport: a shared Google Drive folder of log slots, one per device.** One person's app
creates a folder holding a fixed number of empty log files — the slots, eight say — and shares
it with the other. The slots exist because of what `drive.file` allows, which is all Google
lets a phone app ask for (anything broader means its yearly security assessment). It reaches
a file only when that person's copy of the app made it or the person picked it in Google's
picker. Picking a folder reaches the folder and not what is in it, and a file one person's
app made stays invisible to the other person even once shared (tried against Drive on
2026-12-06; `spikes/drive/spike.py`). So per-device logs created as devices join would each
need picking by hand. Instead the person joining picks every slot once, in one go: the app
opens the picker showing only those files (`file_ids`, with `allow_multiple`), and the grant
holds for that person's later sign-ins and devices. Each device claims a free slot, is the
only one ever to write it, and reads all the others, so no file is written by two devices and
Drive never sees a conflict; both people can read and rewrite every slot. Adding slots later
means the other person picks the new ones. Nothing frees a slot yet: leaving keeps it, since
the others may not have read it all, and a phone erased, reinstalled or replaced claims a new
one, so a ledger of eight runs out after enough of those and can only be started again. Still
to build: adding slots, or taking back one every member has read past and nobody has written
for a long while. A slot goes up in 2 MiB pieces, picked up again where a lost connection left
it, but is still read whole in one call of at most three minutes, so a slot of tens of MiB on a
slow connection can keep failing to read; reading in ranges is the fix when it matters.
Drive has no conditional write, so a device claims a slot by writing an empty log under its id
into an empty one, waiting five seconds
and reading it back, moving on if another device's claim landed meanwhile; a slot it cannot
read is never written over, and a push refuses a slot holding another device's log
(`mt_sync::claim`). Still to confirm on a phone: that a grant made through one of the
project's OAuth clients counts for the others, which Drive appears to do (grants seem to belong to the person
and the project) but the spike only tried from the desktop client. Nothing we host is
involved, and at a ledger's size Drive costs nothing. The transport sits behind a
trait in `crates/sync`, so the tests run without Drive. A refused batch says which kind of
refusal it is. *Waiting*: a row points at one in another device's log not yet read (a row
edited on one device whose parent came from a third), so the transport tries again after
the other logs. *Conflict*: two devices made rows that cannot both stand — overlapping
limits on the same spending, two rows for one bank reference or planned date, a row and its
account in different currencies — and no log will settle it, so the transport stops on that
log and the screens show the person which rows, until the merge rules below take these
over. A row the model refuses is neither, and means a device wrote something it should not
have.

**End-to-end encryption.** The logs are encrypted under a ledger key only the devices hold;
Google stores ciphertext. The key reaches a new device by a QR code shown on one and scanned
by the other, or sealed under a passphrase (`mt_sync::invite`: the folder, every slot and the
key; sealed with Argon2id at 64 MiB and three passes). The app makes that passphrase up — six
words drawn from EFF's large list, about 77 bits (`mt_sync::words`) — rather than let the
person pick one: a sealed invitation can be copied and guessed at offline, and it opens the
whole shared ledger. Typing it back, capitals, spacing and a full stop or comma after a word do
not matter, and a word not on the list is named at once rather than after the stretching. The
field it is typed into turns off autocorrect, suggestions and smart punctuation, which would
swap whole words. The QR code holds the key in the clear, so the screen showing it is kept out of
screenshots, recordings and the app switcher (`FLAG_SECURE` on Android; hidden on capture and
in the background on iOS) and closes once scanned or after a short while. Each device keeps
the folder, its slots, the slot it claimed and the key in its encrypted ledger
(`shared_ledger`, schema revision 6); a backup is written without them, so a leaked backup
cannot open the shared ledger, and a restored device is invited again — someone who loses
their only device rejoins through another member. Joining takes the whole ledger along: rows
another device wrote — kept from a ledger it left, or from a backup — become the joining
device's writes, so it sends them; the joining screen says the device's ledger will be shared.
Restoring works the same way, so a device in a shared ledger that restores a backup holding
rows another device had not sent, or that was taken outside this ledger (before joining it, or
in another), stops first — a restore sends every row the device wrote again, and a backup
records which ledger it was taken in, by folder, never by key (`StoreError::WouldShare`, with how many): the
restore screen tells the person and goes ahead only if they agree
(`restore_sharing_unsent`). Removing someone cannot take back what they have seen, and
neither can a leaked invitation: either means a new key and a new folder.

**Merging.** Rows already carry `updated_at`, a device id and a `dirty` flag, and deletes are
soft so one device does not resurrect what another removed. The default is last write wins
per row. Two people make concurrent edits normal, not rare, so these get their own rules,
each decided in `crates/sync` and tested against two stores before any screen:

- **Starter categories** (built). Each device seeds them on first open, so two devices
  joining one ledger would each bring a full set. Their ids are derived from the starter's
  key, as planned rows' are from the series and the date, and an untouched one is stamped
  2000-01-01 by no device: every device seeds the same rows and none sends them. A rename or
  a deletion is stamped later, so it wins everywhere. A device that seeds after joining still
  only seeds an empty ledger; the rows it would write are the same ones anyway.

- **Planned rows from a series** (built). Both devices top up the same series, so each
  planned row's id is derived from the series and its date, and an untouched one is stamped
  when the series was made, by no device: both write the same row, not two, and neither sends
  it. An edit is stamped later, so it wins everywhere. How far a device has written a series
  (`generated_through`) is its own progress, not an edit: the sync leaves it out of the row it
  sends, so one device's progress never overwrites another's. Changing a series' amount or
  dates does not yet touch the planned rows already written; that comes with editing a series.
- **Counting an account** (built). A count sets the balance. An adjustment keeps what was
  counted, and its amount is the gap from the balance just before it, worked out again on
  each device whenever a row lands before it; that is not an edit, so it is not stamped or
  sent. Two counts of one wallet correct it once, and a row from the other device dated
  before a count is absorbed by it. An adjustment's amount can therefore change after a sync
  (-20.00 becoming 0.00). A count that agrees still writes nothing.
- **Statements.** Inbox lines stay on the device that imported them and do not sync; accepted
  rows do, and are checked against what the other device accepted, by fingerprint and bank
  reference, so one statement imported on both phones is booked once.
- **An edit lost to a newer one.** Last write wins silently; whether the row shows "changed
  on the other device" is decided in this phase.
- **Deleting a category** moves its rows, rules and budgets; the moves must apply cleanly
  wherever they arrive.
- **Budgets on the same spending.** Two devices can each set a limit on one category over
  overlapping dates; today the batch is refused, naming both. The rule settles which stands.
- **Rules that span rows, with the edits that need them.** Categories nest one level only,
  and a transfer is two legs that agree; neither is checked on rows that arrive, because
  nothing can yet move a category under another or record a transfer. Each check lands with
  its edit, since two devices could otherwise nest two categories under each other, or send
  one leg of a transfer without the other.

**What it is not.** Changes arrive when the app syncs — on opening and periodically in the
background — so in minutes, not seconds. Everyone sharing a ledger can edit all of it; there
are no roles.

### Backups and reports

The ledger file cannot be copied to a new device: its key is wrapped by the Android Keystore,
and on the Mac and the iPhone it is in the Keychain. So a backup is its own file, encrypted under a
passphrase the person chooses, that restores onto any device running the app. A report is the
insights for a period, as PDF or CSV.

A report covers a month or a year. `mt-core`'s `report` builds it once, and each app only lays it
out: the rows that happened (confirmed, not deleted, booked on a local date in the period),
oldest first, with totals taken from the same breakdown the Spending screen shows, so the two
never disagree. Moves between the person's own accounts are listed and marked but not counted.
Each currency gets its own section, and a currency with no rows gets none; amounts in two
currencies are never added together. The CSV is one file with a currency column. It is UTF-8
with a byte-order mark and RFC 4180 quoting, money in and money out are separate unsigned
columns, and a text cell a spreadsheet would run as a formula gets a leading apostrophe. The
PDF is A4, laid out in plain Kotlin that the JVM tests check page by page, then drawn with the
platform's `PdfDocument`.

Both are saved through the system's own save dialog, which reaches Google Drive with no
integration of ours: Android's storage picker lists Drive when its app is installed, and
Google Drive for desktop is an ordinary folder on a Mac, and the iPhone's Files picker lists
Drive when its app is installed. Automatic backups to Drive come
later, through Google sign-in with the `drive.file` permission only.

## Ingestion

### Categorisation fallback chain **[expensave]**

Every ingested row runs the same ladder, and it stops at the first hit:

1. a category named explicitly in the source file
2. a matching `category_rules` pattern, by priority
3. **the user's own most recent transaction with the same label or counterparty** — learning
   from history, no machine learning, a handful of lines
4. Uncategorised

Step 3 is the one that makes this feel smart, and it's where repeat MoMo merchants get
classified for free. Corrections made in the inbox write back as new rules.

### Handler plug-in shape **[expensave]**

Each source implements one interface: `supports(file_or_message)` plus `parse(...)` returning
candidate rows. A resolver walks registered handlers until one claims the input. Adding GCB
or Ecobank CSV later is a new handler and nothing else. Planned handlers: MoMo SMS, bank alert
SMS, generic CSV with a stored column mapping, OFX (several banks export it and the fields
are defined, unlike CSV), Dollarbird-style export for migration.

### Duplicate detection

One purchase can arrive as an SMS, a CSV row and a receipt. Matching is on amount + account +
a date window of a day or two + a counterparty fingerprint, surfacing suspected pairs for the
user to merge rather than merging silently. Expensave matches on amount + same calendar date
only, which would quietly merge two separate GHS 20 trotro fares — the idea is right, the
threshold isn't.

### SMS, specifically

Highest value of the four and the reason we're building rather than deploying expensave. A
background receiver catches MoMo and bank alerts, calls straight into Rust, runs the pattern
table, and drops candidates into the inbox. Never auto-commit a parsed message straight to the
ledger; formats change without notice and a silent mis-parse poisons the numbers quietly.

Android only — iOS gives apps no access to SMS at all, and never will. On Android this is
publishable: Google's restricted-permissions policy carries an exception row for "SMS-based
money management", example given being budgeting apps, covering READ_SMS, RECEIVE_SMS,
RECEIVE_MMS and RECEIVE_WAP_PUSH. It is granted by review, not by right — see Publishing below
for what that forces on the design.

### Receipts

Last. Camera, then on-device OCR or a vision model call, pulling total, merchant and date into
the same inbox. Worth it for cash spending that leaves no SMS trail; lowest return per hour of
the four.

## Analysis

**Reporting scaffolding** **[expensave]**: one generic report service parameterised by a date
grouping format, carrying a running balance across the period, specialised into daily, monthly
and by-category. Write it once, in Rust, and both apps show it.

- **Where it went** — month view, category breakdown, per-category trend, search.
- **Budgets** — monthly cap per category, warning at 80% and at breach. Caps are per currency;
  a cedi budget and a dollar budget are separate budgets, not one converted number. Expensave
  has nothing here, so this is ours from scratch.
- **Outlook** — falls out of the pending-row balance walk. Shows the running balance forward
  and the date it goes negative, if it does. This is the feature that changes behaviour; the
  pie charts just confirm what you suspected.
- **Accounts** — balance per account and per currency, plus a converted total clearly labelled
  as an estimate.
- **Reconciliation** **[expensave]** — "I counted my wallet, it's GHS 340 as of today" creates
  the single adjusting transaction that makes the ledger agree. Small feature, big for cash.

## Publishing

The long-term plan is a public app on both stores, not a personal build. That changes four
things.

**The SMS exception is conditional, and the conditions are architectural.** Google grants it
on review via the Call Log & SMS Permissions Declaration Form, and the spyware policy says a
budgeting app "may not exfiltrate or share non-financial or personal SMS history". So: parsing
runs entirely on-device, the receiver filters to known financial senders before anything is
read into memory, and nothing parsed from a message leaves the device except as a confirmed
row inside a backup or report the person saves themselves — never raw message text, never an
unmatched message, never a sender list. Prominent disclosure
and consent on first run, separate from the system permission dialog. Plan for the exception to
be questioned at some review, because it is described as temporary and granted case by case.

**Therefore the product must be good without SMS.** iOS can never have it, and an Android
grant can be withdrawn. Manual entry, CSV/OFX import and receipt capture carry the product;
SMS is the thing that makes the Android version feel magic. Build and market it in that order.
Building both apps in parallel enforces this: a feature that only works on Android is visible
as a hole in the iOS build the same week it is written.

**Rule distribution becomes a support problem.** Every bank and wallet another user has is a
format you don't have. `category_rules` and SMS patterns ship as a versioned pack inside the
app, so adding a bank is an app update. If that proves too slow, a signed pack file on free
static hosting can carry them between releases without becoming a server. Pair it with an
explicit, user-initiated "this message didn't parse — share a redacted sample" action, which
hands the person a file or an email to send themselves. Never an automatic upload of
unmatched text; that is exactly the thing the policy forbids.

**Compliance furniture, much lighter now.** With nothing stored by us, the Play Data safety
form and App Store privacy labels can say no data is collected, and must stay true. A privacy
policy URL is still needed, and still has to describe what happens: the ledger stays on the
device, and backups and reports go only where the person sends them. "Erase everything" on
the device is the deletion feature and the backup file is the export.

**Apple's developer account is required.** The iPhone app reaches people only through the
App Store or TestFlight, and both need Apple's paid developer account (US$99 a year). The
same account signs and notarises the Mac app so it opens without a warning. It is the one
running cost the product keeps; budget for it before the Apple apps reach anyone else.

**The public web surface is a static site**, written whenever launch approaches: what the app
is and where to get it. It is not the app.

## Phasing

Phases 0 through 4 were built against the server and the browser; the rules they wrote live
on in `mt-core` and the device's screens use them. From here the order is the two apps.

| Phase | Deliverable | Rough size |
|---|---|---|
| 0 | `core`: money, balance walk, categorisation ladder, recurrence, budgets, dedup — tested | small ✅ |
| 1a | The turn to native: `crates/ffi` over UniFFI, `crates/store` with the SQLite schema and the change bus, an app on each platform that opens an encrypted ledger and reads a balance back | medium ✅ |
| 2–4 | Server, browser client, analysis, repeating rows, statement import — built, then retired by [0004](decisions/0004-no-server.md) | ✅ (removed) |
| 6a | Android's screens on the device ledger: ledger, entry, accounts, categories, insights, budgets, repeating rows, counting, sorting | medium ✅ (Android) |
| A | Android to the browser's old reach: statement import with the review inbox on the device, a Settings screen | medium ✅ (Android) |
| B | Backups and reports: save a report (PDF/CSV), back up to a passphrase-encrypted file, restore from one, erase everything — all through the system save dialog | medium ✅ (Android) |
| C | A shared ledger: two people (or one person's phone and Mac) editing the same ledger, through a Google Drive folder they share, end-to-end encrypted, no server — see Sync above | large |
| D | The Apple apps: one SwiftUI codebase over `MoneytrackKit` with a Mac and an iPhone target, the ledger key in the Keychain, the Android screens to parity including sync — import and reports laid out for the Mac's big screen, entry kept under five seconds on the iPhone | large |
| E | SMS ingestion on Android, rules learning from corrections | medium |
| F | Automatic backups to the person's Google Drive (`drive.file` only), optional; smaller than it was, since C brings the Drive sign-in | small |
| G | Receipt scanning | medium |

Backups come before the Apple apps because a phone lost without one loses everything, and that
stops being hypothetical the day a second person uses the app. The shared ledger comes after
backups because it is built from the same pieces — an encrypted file and a key carried by a
passphrase or a QR code — and before the Apple apps so they are built with sync from the start
rather than having it fitted afterwards.

## Things that will bite

1. **SMS formats drift.** Patterns live in the database, versioned, and every unmatched
   message is logged so a new rule is a row, not a release.
2. **Duplicates across sources.** First-class feature, not a cleanup script. See above.
3. **Transfers.** Bank → MoMo is neither income nor spending. Get the pairing right early or
   every report is wrong.
4. **Multi-currency reporting.** Decided for now: a report keeps each currency in its own
   section and never converts, because no rates are recorded yet. A converted GHS total, at
   transaction-date rates and labelled as converted, comes with `fx_rates`.
5. **Sensitive data stays on the device, so the device is where it is lost.** The ledger is
   encrypted and the app is behind device authentication. A backup file leaves the device by
   design, so it is encrypted under the person's own passphrase, and a forgotten passphrase
   cannot be recovered by us — say so plainly when they set it. No analytics, and no
   third-party crash reporter that could carry transaction text or labels, anywhere.
6. **Other people's banks.** Unbounded format work once published. Rule packs and a redacted
   user-submitted sample flow are the containment; there is no version where you parse every
   Ghanaian bank correctly on day one.
7. **Discipline, not software, is the usual failure.** Manual entry has to be under five
   seconds: amount, category, done, with account and date defaulted.
8. **Two codebases drifting** — Kotlin on Android, Swift on the Mac and iPhone. The containment is that no screen decides
   anything — every number, list and validation comes from the same Rust call on both — plus a
   parity pass at the end of every phase. Drift found later than that is expensive.
9. **The FFI surface growing without limit.** Each screen-shaped query is one more published
   function. Watch the count; past about thirty, the line is in the wrong place.

## Not porting from expensave

Float money. The denormalised balance column plus cron repair. Regex rules compiled with
errors suppressed (`@preg_match`) — a bad pattern should fail loudly at save time. The
amount-plus-same-day duplicate check. And the conflation of account, container and currency
into one "calendar" object, which is precisely what blocks the multi-currency case.

## Settled

- **No server.** Each device keeps its own ledger; reports and backups go where the person
  sends them. See [decisions/0004-no-server.md](decisions/0004-no-server.md).
- **One set of rules, in Rust.** Two implementations of the arithmetic eventually disagree
  about someone's money. One `mt-core`, compiled into both apps, removes the class of bug
  rather than testing for it.
- **The UIs are native and the storage layer is not.** See
  [decisions/0001-native-uis.md](decisions/0001-native-uis.md).
- **Android, then the Mac and iPhone together from one SwiftUI codebase.** The Mac takes
  the sit-down place the browser held; the iPhone is the phone app for everyone without
  Android. The SMS story is Android-only and the product has to be good without it.

## Open questions

- For the shared ledger: whether an edit lost to a newer one is shown, and how; and what the
  person who removes someone sees happen to the folder.
- How many slots a shared ledger starts with, and how a full one gets more (see Sync).
- Compacting a log. Every entry stays in its slot for good and the whole slot is rewritten on
  each push, so the upload grows with the ledger's history: fine for years of one household's
  rows, not forever. A device could start a new log holding only each row's latest write once
  its slot passes some size, readers already handling a new epoch.
- Rule pack signing, if packs are ever fetched rather than bundled: a detached signature, or
  something closer to a transparency log?
- The working name.
