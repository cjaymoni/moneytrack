# Architecture

Companion to [PLAN.md](PLAN.md), which covers *what* is being built and in what order. This
document covers *how* it is put together and why. Written 2026-11-10, revised twice on
2026-11-15 — once when the UI decision was reversed, and again when the web client became the
thing being built — and revised again on 2026-12-02, when the server and the web client were
retired. The reversals are argued in
[decisions/0001-native-uis.md](decisions/0001-native-uis.md),
[decisions/0002-web-first.md](decisions/0002-web-first.md) (now superseded) and
[decisions/0004-no-server.md](decisions/0004-no-server.md).

§3, §4 and §4a describe code that exists, and so does most of the Android app. The Mac and
iPhone screens are not built yet; where this document says how it will be put together, it is a plan. §6 —
backups and reports — is built in Rust and on Android; the Apple screens for it are a plan.

`moneytrack` is a working name.

---

## 1. The decision

**A Rust core and store. Native apps — Android in Compose, and macOS and iPhone from one
SwiftUI codebase — each holding its own encrypted ledger. No server.**

Everything that decides what a number is — money arithmetic, the balance walk, the
categorisation ladder, recurrence expansion, duplicate scoring, budget evaluation, statement
and SMS parsing — is one Rust crate, `mt-core`. The apps compile it in through UniFFI along
with `mt-store`, which keeps the ledger in an encrypted SQLite file on the device.

The Android app is in Jetpack Compose. The Mac and iPhone apps will be one SwiftUI codebase,
built together. Nothing a person records leaves the device unless they
send it somewhere themselves: reports and backups are files they save, on the device or in
their own Google Drive (§6).

### Why Rust holds this much

There are two apps, in two languages, and both compute balances, budget state and whether
two rows are the same transaction. Two implementations of those rules will eventually
disagree, and a phone and a Mac disagreeing about someone's balance is the bug class that
destroys trust in a finance app and consumes its support budget. One compiled implementation
cannot drift. (The argument was first made about a client and a server; it holds unchanged
for two clients.)

That argument used to stop at the rules, because a single Flutter tree gave one implementation
of the storage layer for free. Two native apps do not. Leaving SQLite to the platforms would
mean the schema, the migration sequence, every query behind every screen and the whole
import and backup paths written once in Room and once in GRDB, kept in agreement by discipline —
which is the thing this architecture was shaped to avoid, reintroduced one layer down. So the
boundary moves: Rust owns the database.

### Why there is no server

Two reasons, argued in full in [decisions/0004-no-server.md](decisions/0004-no-server.md).
A server is a machine to rent, patch, back up and watch for as long as anyone uses the app,
and without one the running cost is zero. And a hosted ledger made us a data controller of
other people's financial records, with everything that brings; with no server, almost all of
it falls away, and the SMS exception's condition — nothing but a confirmed transaction leaves
the handset — becomes nothing leaves at all.

### Why a Mac rather than the browser

Without a server the browser client had nothing behind it. A Mac app covers the same
sit-down case — importing a statement, reviewing a month, setting budgets — keeps its ledger
in a file rather than in browser storage, and is cheap at the Rust level: the XCFramework
already carries an `aarch64-apple-darwin` slice, built so `swift test` runs on the laptop.

### Why the UIs are native

Four reasons, in the order they carry weight.

**The design is already two designs.** `design/ADAPTIVE.md` specifies Material 3 on Android and
HIG on Apple platforms — different navigation, different sheet behaviour, different icon sets, different
back gesture, different type scales — and the review screenshots in `.impeccable/review/` come
in `phone-ios-*` and `phone-android-*` pairs. Flutter's economy is one widget tree for both
platforms. We had already given that up on paper before any screen was built.

**The hardest feature is native anyway.** The Android SMS receiver is Kotlin, lives in a
broadcast receiver that must survive app kill, and under Flutter had to hop over a
MethodChannel to reach the parser. Native, it calls Rust directly.

**Web was the soft spot and web is gone.** Flutter's WASM target carried the one risk §1 used
to flag. The browser came back once as a thin client over a server and has gone again with
the server (§1), so the single tree has nothing left to buy. The desktop that replaces it is
a Mac, and SwiftUI covers a Mac and an iPhone from one codebase.

**A published consumer finance app is judged on feel.** Dynamic Type, predictive back,
platform haptics, widgets and the system sheet behaviours are what "it feels like a real app"
is made of, and they are free in the native toolkits and work in Flutter.

### Alternatives rejected

**Flutter, which is what this document said until 2026-11-15.** Still the better answer for a
product with one design across platforms, a web target and a lone developer counting hours.
None of those three conditions survived contact with the design work.

**A thin browser over a hosted server**, which is what this document said from 2026-11-15
until 2026-12-02, and which was built through phase 4. Rejected for what it costs to run and
for what it makes us responsible for: other people's financial records on a machine we pay
for. The code is in git history.

**A local-first browser app** — `mt-core` and `mt-store` compiled to WASM, SQLite kept in the
browser. Rejected twice now, for the same reason: clearing site data deletes the ledger, and a
finance app whose records a stray browser setting can erase is not a finance app. A backup
file would soften that, not fix it.

**Kotlin Multiplatform with the rules in Kotlin.** Would give shared logic across Android and
the Apple apps only if the Apple side took Kotlin too, and would throw away a Rust core that is
written and tested. That is the Dart-core proposal with a different accent, and it was rejected
for the same reason. KMP
over an *unchanged* Rust core adds a third language to the sandwich for no gain.

**Rust UI — Tauri 2 mobile, Dioxus.** Rejected in the original decision and still rejected: no
body of published consumer finance apps on that path, and the broadcast receiver sits exactly
where the stack is least travelled.

**React Native.** Third on the merits before, and now competing against two native toolchains
rather than one cross-platform one. No.

**Hand-rolled C ABI plus JNI.** Total control over the boundary, and a large amount of
hand-written `unsafe` on both sides of it plus a JNI layer maintained by hand. UniFFI generates
that layer from the same Rust signatures, which is the whole point of it.

### Cost accepted

Every screen is built twice — Compose and SwiftUI — and two screen-test suites run. Features
will be tempted to drift between the platforms, and the containment is that nothing a screen
*decides* lives in a screen: both apps call the same Rust for every number, every list and
every validation, so divergence shows up as a layout difference rather than as two different
answers. Android is the reference the Mac and iPhone apps are built against. Feature parity, SMS aside, is a
review item at the end of every phase.

A person's devices do not share a ledger yet. Each is separate until the phase C sync joins
them; the merge and the store's side of it exist, the transport does not (§2, `docs/PLAN.md`).

The cross-compilation matrix is Android (NDK) and Apple only, no WASM, with an XCFramework
build step and a Gradle module wrapping a `.so`.

---

## 2. Shape

```
   ┌────────────────────────┐          ┌────────────────────────┐
   │  Mac + iPhone (SwiftUI)│          │  Android app (Compose) │
   │  one codebase,         │          │  the reference app     │
   │  not built yet         │          │                        │
   └───────────┬────────────┘          └───────────┬────────────┘
               │   UniFFI (Swift)                  │  UniFFI (Kotlin)
               └─────────────────┬─────────────────┘
                 ┌───────────────▼──────────────────────────┐
                 │        mt-ffi  ·  mt-store               │
                 │  the handle · SQLite · change bus        │
                 └───────────────┬──────────────────────────┘
                 ┌───────────────▼──────────────────────────┐
                 │              mt-core  (Rust)             │
                 │  money · ledger · rules · recurrence     │
                 │  dedup · budget · ingest                 │
                 │       no I/O, no clock, no DB            │
                 └──────────────────────────────────────────┘

   Outside the boxes, and only when the person chooses: a report or a backup file,
   saved through the system's own dialog — to the device, or to their Google Drive.
```

`mt-core` is at the bottom of both apps and is the reason they agree. Neither has a second
implementation of a rule in it.

### Repository layout

```
moneytrack/
├── docs/                  PLAN.md, ARCHITECTURE.md, SCHEMA.md, decisions/
├── crates/
│   ├── core/              mt-core — pure, no I/O. The only place rules live.
│   ├── store/             SQLite, migrations, repositories, the change bus.
│   └── ffi/               UniFFI surface: the published API, nothing else.
├── ios/                   Xcode project + MoneytrackKit (the Swift package). The Mac and
│                          iPhone targets share its SwiftUI views.
├── android/               Gradle: `core` (bindings + .so) and `app` (Compose screens).
├── tools/                 bindings.sh, ffi-build.sh, android-libs.sh.
├── db/                    the device schema, sqlite/, and its constraint tests.
└── design/                HTML references, tokens, ADAPTIVE.md.
```

`crates/server/`, `web/` and `db/postgres/` were removed on 2026-12-02 with
[decisions/0004-no-server.md](decisions/0004-no-server.md). `app/` and `crates/bridge/` went
earlier, with Flutter. `packs/` and CI workflows are still to come.

**The Apple apps, as planned.** One set of SwiftUI views in the Xcode project, built for the
iPhone and for macOS, both depending on `MoneytrackKit` and through it on the XCFramework's
existing slices — iPhone, simulator and `aarch64-apple-darwin` — so no new Rust target and no
new build script. The ledger key comes from the Keychain through the `LedgerKey` that
`MoneytrackKit` already has, on both. Layout differs where the screens do: the Mac gets the
wide import review and reports, the iPhone the five-second entry. Whether that is one
multiplatform target or two targets over shared views is decided when the work starts.

**The sync crate, being built (phase C).** `crates/sync` (`mt-sync`) is the merge, kept
pure: which copy of a row wins (last write per row, then device id; soft deletes are writes
like any other) and the shape of a row as it travels (`Row`). `mt-store` depends on it, not
the other way round: the store reads what this device has not sent (`unsent`), marks it sent
only if it was not edited since (`mark_sent`), and applies what another device sent
(`apply_incoming`), all or none. The transport is there too: per-device change logs in a Drive
folder the person shares, sealed under a key only the devices hold, read and written through
the `Slots` trait so its tests run in memory.

**The Drive crate (phase C).** `crates/drive` (`mt-drive`) is `Slots` over Google Drive's REST
API, plus making a ledger's folder and sharing it. It speaks HTTPS itself (`ureq` over
`rustls` with `ring` and Mozilla's root list, so no platform TLS and the same code on both
phones) and takes an access token per call, which the app's own Google sign-in supplies; it
keeps no token. `mt_ffi::sharing` puts it together with the store and the sync for the apps.

Nothing generated or built is in source control. `tools/bindings.sh` writes the Swift and
the Kotlin from the library itself, `tools/ffi-build.sh` assembles the XCFramework, and
`tools/android-libs.sh` writes the `.so` per ABI.

---

## 3. The boundary

The old rule was **values cross, handles do not**, and it held because storage lived on the
other side. Now it reads:

> **One handle crosses, and it is the store. Everything else is values.**

An app opens a `Store` once, holds it for the process lifetime, and passes owned values across
every call it makes on it. No connection, cursor, statement, row iterator or file handle is
ever visible to Swift or Kotlin. The core below is untouched by this: it still receives owned
values and still has no idea a database exists.

### What is in Rust

- **Storage.** `mt-store` opens the encrypted SQLite file, runs migrations, and exposes typed
  repositories. `db/sqlite/0001_init.sql` stops being a statement of intent that a Dart schema
  mirrors and becomes the thing that actually runs.
- **Queries behind the screens.** The ledger list, the inbox, account balances, the breakdown,
  the outlook. A screen asks for a page of rows already shaped for display; it does not
  assemble one from a join it wrote itself.
- **Backups.** Writing a ledger out as one passphrase-encrypted file and reading it back
  onto a new device (§6). Not built yet; it belongs here so both apps make the same file.
- **Every rule**, as before.

### What stays native

- **Rendering, navigation, state restoration, accessibility.** The entire reason for the pivot.
- **The SMS broadcast receiver** (Kotlin, Android only), which calls into Rust directly.
- **Camera, photo library, file picking, share sheets.**
- **The Keychain / Keystore** holding the database key, biometric unlock, and — when automatic
  Drive backups come — the OS scheduler that wakes one (`WorkManager` on Android) and the
  Google sign-in that authorises it.
- **The save and open dialogs** a person uses to put a report or a backup somewhere, which is
  how either reaches their Google Drive (§6).
- **Notifications and widgets.**

### Reactivity, which drift used to provide

Flutter's drift gave live queries, and the inbox and the running balance were going to lean on
them. The replacement is explicit and small: the store carries a change bus. Every write
publishes a revision and the set of tables it touched; the apps subscribe through a UniFFI
callback interface, wrapped as an `AsyncStream` in Swift and a `Flow` in Kotlin, and re-run the
queries that care. Re-querying local SQLite is cheap, the invalidation is visible rather than
inferred, and it behaves identically on both platforms because it is one implementation.

### Threading

Every call that touches the database is exposed as async — `await` in Swift, `suspend` in
Kotlin — so no screen can block the main thread by accident. Writes serialise behind a single
writer; reads run concurrently against WAL. (UniFFI supports this with an async runtime
attribute on the export; the exact arrangement gets pinned when the crate is wired.)

### What the surface looks like

The rule calls already existed, tested, in `crates/bridge`; they moved to `crates/ffi` with
their DTOs, their enums and their error type, and their bodies did not change. The store
calls are new. As built:

```rust
// crates/ffi/src/store.rs — the handle, and what goes through it.

pub async fn open_store(path: String, key: Vec<u8>) -> Result<Arc<Store>, StoreError>;

impl Store {
    pub fn device_id(&self) -> String;                 // sync: read once, at open
    pub fn revision(&self) -> u64;                     // sync: a counter in memory
    pub fn subscribe(&self, observer: Arc<dyn ChangeObserver>) -> Result<u64, StoreError>;
    pub fn unsubscribe(&self, subscription: u64) -> Result<(), StoreError>;

    pub async fn create_account(&self, account: NewAccountDto) -> Result<AccountDto, StoreError>;
    pub async fn accounts(&self) -> Result<Vec<AccountDto>, StoreError>;
    pub async fn record_transaction(&self, transaction: NewTransactionDto)
        -> Result<TransactionDto, StoreError>;
    pub async fn transactions_for_account(&self, account_id: String)
        -> Result<Vec<TransactionDto>, StoreError>;
    pub async fn account_balance(&self, account_id: String, basis: BalanceBasis)
        -> Result<MoneyDto, StoreError>;
    pub async fn account_balances(&self, basis: BalanceBasis)
        -> Result<Vec<AccountBalanceDto>, StoreError>;
}

// crates/ffi/src/api.rs — the rules, over rows the caller is holding. Unchanged.
pub fn walk_balance(..) -> Result<WalkDto, BridgeError>;
pub fn evaluate_budgets(..) -> Result<Vec<BudgetStatusDto>, BridgeError>;
pub fn expand_recurrence(..) -> Result<GenerationDto, BridgeError>;
pub fn categorise_candidate(..) -> Result<CategorisationDto, BridgeError>;
pub fn score_duplicates(..) -> Result<Vec<DuplicateReportDto>, BridgeError>;
pub fn instances_in_scope(..) -> Result<Vec<String>, BridgeError>;
pub fn compile_rules(..) -> Result<(), BridgeError>;      // refuse a bad pattern at save time
pub fn validate_transfer(..) -> Result<(), BridgeError>;  // refuse legs that disagree
pub fn parse_amount(input: String, currency: String) -> Result<MoneyDto, BridgeError>;
pub fn format_amount(amount: MoneyDto) -> Result<String, BridgeError>;
```

That is the surface as phase 1a left it. The Android screens since have added insights,
plans, counting, category edits and sorting (`insights.rs`, `plans.rs`, `upkeep.rs`), so the
count is well past the twenty-four it was then; §10's line in the sand needs a recount before
import and backups add more.

Every call that touches the database runs on a blocking pool and reaches the apps as `await`
in Swift and `suspend` in Kotlin. The three that only read something already in memory stay
synchronous, because making them async would be noise.

The conventions the bridge settled stayed settled, because they were right for reasons that
had nothing to do with Dart. Every function returns a `Result`, and the error names the field
that caused it rather than computing a plausible wrong number. Ids, instants and dates cross
as text in the spellings the sync wire already commits to. Money crosses as minor units plus
a code — never a decimal string, never a double. The time zone crosses as a table of offsets
the platform supplies, with the window it was built for, and a question reaching past that
window is refused rather than answered from the base offset and quietly put in the wrong
month.

UniFFI maps these the way the two languages expect: records become Swift structs and Kotlin
data classes, enums become Swift enums and Kotlin sealed classes — so a new variant is a
compile error on both sides rather than a silent `else` branch — and `Result::Err` becomes a
Swift `throws` and a Kotlin exception.

One thing the move cost, and it is worth writing down. `StoreError` is a mirror of
`mt_store::StoreError`, variant for variant, except for the one that carries a conversion
failure: that crosses as the message rather than as a `BridgeError` nested inside it. An app
has nothing to do with the difference between a malformed id and a malformed date beyond
showing it and logging it, and the field name — which is the part a developer needs — is in
the message either way.

### The unsafe policy under UniFFI

The workspace forbids `unsafe_code` outright, with no exception anywhere. Under
`flutter_rust_bridge` the FFI crate needed one, because the generated glue was a file in that
crate. UniFFI writes its scaffolding from a macro instead, and the compiler does not fire lints
inside another crate's macro expansion, so the boundary's own `unsafe` still exists without any
code written here needing an `allow`. The policy is written out in full in the workspace
`Cargo.toml`, beside the lint it governs.

---

## 4. The core crate

Unchanged by this revision, and the reason the revision is cheap. Phase 0 is built and tested.

```
crates/core/src/
├── money.rs        Money(i64 minor units, Currency). No floats, ever.
├── model.rs        Tx, Account, Category, Budget, RecurringRule, Candidate.
├── ledger.rs       the balance walk — the heart of the product.
├── categorise.rs   the categorisation ladder.
├── recurrence.rs   cadence expansion + RecurrenceScope edit semantics.
├── dedup.rs        duplicate scoring across sources.
├── budget.rs       cap evaluation, thresholds.
└── ingest/         CSV with a stored column mapping, OFX; SMS to come.
```

### Money

```rust
pub struct Money { minor: i64, currency: Currency }
```

Integer minor units with the currency attached, always. There is no `f64` anywhere in this
crate and the lint config forbids it. Addition of two different currencies does not compile
into a silent result — it returns `Result<Money, CurrencyMismatch>`. A transaction keeps the
currency it happened in forever; conversion is a presentation concern using the rate for that
transaction's date, so historical reports do not move when the cedi does.

### The balance walk

The central idea from PLAN.md: a transaction's `status` is `Pending` or `Confirmed`, and
future-dated pending rows *are* the forecast. The walk does not distinguish past from future.
Sort by `booked_at`, accumulate, emit a point per row. One function serves the history screen,
the outlook screen and the "when do I go negative" warning. There is no projection engine and
no second code path, which is the whole reason the pending model was adopted.

Transfers are a pair of rows linked by `transfer_id`; the walk nets them so moving money from
bank to MoMo is neither income nor spending. Getting this wrong makes every report wrong, so it
is covered by tests before anything else in `ledger.rs`.

### The categorisation ladder

Borrowed from Expensave (ideas only — it is GPL-3.0, see PLAN.md). First hit wins:

1. a category named explicitly by the source file
2. a `category_rules` pattern match, by priority
3. **the user's own most recent transaction with the same label or counterparty**
4. Uncategorised

Step 3 is the one that makes it feel clever, and it is a lookup, not machine learning.
Corrections made in the inbox write back as new rules, so the system learns by being used.

Patterns are data, not code. They live in rule packs (§7) and in rules learned from use, and both carry `matched_field`
and `priority`. A malformed pattern fails loudly at save time — never compiled with errors
suppressed, which is the trap in the prior art.

### Parsing

```rust
pub trait SourceHandler {
    fn supports(&self, input: &RawInput) -> bool;
    fn parse(&self, input: &RawInput) -> Result<Vec<Candidate>, ParseError>;
}
```

A resolver walks registered handlers until one claims the input. Adding a Ghanaian bank is a
new handler or, better, a new pattern in a rule pack. Handlers never produce a `Tx` directly —
they produce a `Candidate`, which lands in the inbox for confirmation. Nothing parsed is ever
committed to the ledger unreviewed; SMS formats change without notice and a silent mis-parse
corrupts the numbers quietly.

---

## 4a. The store crate

`mt-store` is built — the schema runs, the repositories and the balance queries are there, and
the change bus is wired through to both apps.

```
crates/store/src/
├── open.rs         opening, the key, the pragmas, and the handle itself
├── migrate.rs      the migration sequence; db/sqlite/0001_init.sql is what it runs
├── sql.rs          the only place that knows how a column is encoded
├── repo/           one module per table, plus suggestions, sorting and category edits
├── query/          the reads behind the screens
└── change.rs       the revision counter and the change bus
```

Repositories hand out `mt-core` values and never leak a `rusqlite` type at all: rows come out
as core values, go through the rules, and leave the FFI as DTOs. Encryption is SQLCipher
through `rusqlite`, built from source with its own crypto rather than linked against whatever
the platform ships — an Android handset has no SQLCipher at all, and iOS ships a plain SQLite
that would open the file unencrypted without saying so. The key is 32 raw bytes, generated on
first run and kept in the Keychain (iPhone and Mac alike) or wrapped under an Android
Keystore key, and handed to `open_store` as bytes. Rust never touches the secure enclave.
Because the key never leaves the device, a copy of the ledger file opens nowhere else — which
is right, and is why a backup has to be its own file (§6).

Two decisions worth naming, because they are the ones a profile will eventually argue with.
One connection behind a mutex, which is honest for a database with one writer and queries
that run in microseconds, and visibly the first thing to change if a screen ever waits on it.
And instants are rounded to the millisecond the column holds *before* the row is built, so
the row a caller is handed back after a write is the row on disk — without that, `updated_at`
means one thing in memory and another in the file, and `updated_at` is what last-write-wins
would resolve conflicts on if sync between a person's devices is ever built.

The schema still carries the columns a sync would need — `dirty`, `server_seq`, the device
watermarks — and nothing reads them. They are kept so the path in §2 stays open, and removing
them would be its own change.

---

## 5. Data flow

### SMS capture (Android only)

```
BroadcastReceiver (Kotlin)
  └─ sender allow-list check            ← before the body is read into memory
     └─ UniFFI: offer_message(sender, body)
        └─ mt-core::parse_message       ← on-device, always
           └─ mt-core::categorise
              └─ inbox_items (SQLite, in Rust)
                 └─ change bus → the Review screen's badge
                    └─ user confirms
                       └─ transactions
```

Not built yet; phase 7. The allow-list check happening *first* is a policy requirement, not an
optimisation — the Play exception for "SMS-based money management" forbids a budgeting app from
exfiltrating non-financial or personal SMS history. Raw message text never leaves the device
and is not retained after parsing; with no server, nothing parsed from it leaves either. An
unmatched message is counted, not stored, and can only be shared by an explicit user action
that sends a redacted sample (§7).

### Manual entry

The target is under five seconds: amount, category, done, with account and date defaulted. One
`record_transaction` call writes straight to `transactions` as `Confirmed`, bypassing the
inbox. This path must work perfectly on the Mac and the iPhone, where SMS does not exist and never will.

### Import

File, picked through the system dialog → `mt-core`'s `ingest` (a CSV through the column
mapping set once per account, or an OFX with no mapping) → `Vec<Candidate>` →
`score_duplicates` against existing rows → the device's `inbox_items`, where the person
accepts, merges or rejects each line. Matching is amount + account + a date window of a day or
two + a counterparty fingerprint. Not amount-and-same-day alone, which would quietly merge two
separate GHS 20 trotro fares.

The parsers are built and tested in `mt-core`; the inbox screens on the device are not.
Statement import used to run on the server, with its own inbox table
([decisions/0003-server-inbox.md](decisions/0003-server-inbox.md), superseded); it now runs
in each app against the table the device schema always had.

### Sync

None. Each device's ledger is its own, and no device sees another's rows.
§2 says what is kept open for a sync between a person's own devices, through a file they hold.

---

## 6. Backups and reports

Both are files the person saves. Both are built in Rust and on Android; the Apple apps will
call the same Rust.

**A backup is its own file, not a copy of the ledger.** The ledger file is encrypted under a key
that never leaves the device (§4a), so a copy of it restores nowhere. A backup is the ledger
written out and encrypted under a passphrase the person chooses, and "Restore from a file" on a
new device reads it back in. The writing and reading belong in Rust, so every app
makes the same file and any can restore another's — an Android backup onto an iPhone included. Because a lost phone with no backup is
a lost ledger, the app reminds people to make one.

**A report** covers a month or a year and is saved as PDF or CSV. It gives where the money went
and came from by category, then every row that happened, one section per currency. The totals
come from the same `mt-core` breakdown the Spending screen uses, so the screen and the report
never disagree. `mt-core` builds the report and writes the CSV; each app only lays out the PDF.
Budgets, the outlook and balances are not in it yet.

**Where they go.** Through the system's own save dialog, which already reaches Google Drive:
on Android the storage picker lists Drive whenever the Drive app is installed, and on the Mac
Google Drive for desktop is an ordinary folder. No sign-in and no OAuth client for this step.

**Automatic backups to Drive, later and optional,** need Google sign-in with the `drive.file`
permission, which lets the app see only files it created. Asking for that rather than wider
Drive access keeps the app out of the paid security assessment Google requires for restricted
Drive permissions.

## 7. Rule packs

Every bank and wallet another user has is a format we do not have, and that work is unbounded.
SMS patterns and default categories ship as a versioned pack inside the app, so a new bank's
format arrives with an app update. If that proves too slow, a signed pack on free static
hosting can carry them between releases — a file, not a server.

The feedback loop is explicit and user-initiated: a "this message didn't parse — send a
redacted sample" action, which strips digits and names locally and shows the user exactly what
will be sent before it is sent. With no server it goes wherever the person sends it, an email
for instance. There is no automatic upload of unmatched text. That is precisely what the policy
forbids, and it would also be the wrong thing to do.

---

## 8. Security and privacy

- No hosted data. Nothing a person records reaches anything we run, because we run nothing.
- Local database encrypted at rest with SQLCipher; the key lives in the Keychain or the
  Android Keystore, gated behind device authentication, and reaches Rust as bytes at open.
- Backups encrypted under the person's own passphrase before they leave the app, so a backup
  in Drive is unreadable to anyone without it. (§6)
- On-device parsing, allow-list before read, no raw SMS off the device, ever. (§5)
- No third-party analytics or crash reporter that could carry transaction text or labels.
- Deletion is "erase everything" on the device; export is the backup file and the reports.

The Play Data safety form and the App Store privacy labels must describe what the app actually
does. With no server they can say that nothing is collected, and keeping that true is the main
reason the architecture is shaped this way. Google sign-in, if automatic Drive backups are
built, has to be described there too.

---

## 9. Build and test

| Target | Triple | Produces |
|---|---|---|
| Android arm64 | `aarch64-linux-android` | `.so` via cargo-ndk, in a Gradle module |
| Android x86_64 | `x86_64-linux-android` | emulator |
| iOS device | `aarch64-apple-ios` | staticlib, into an XCFramework |
| iOS simulator | `aarch64-apple-ios-sim` | staticlib, into the same XCFramework |
| macOS | `aarch64-apple-darwin` | staticlib, into the same XCFramework — today for `swift test`, later for the Mac target |

No WASM. Bindings are generated in the same step as the libraries and never hand-edited.

Testing follows the boundary, which means most of the product is testable without a device:

- **`mt-core`** carries the rule tests — the balance walk, transfer netting, the categorisation
  ladder, recurrence scopes, duplicate scoring, budget thresholds, statement parsing — and
  `schema_agreement.rs`, which holds the SQLite schema to the core's enums and currencies.
  Seconds, no device, no database, no screen.
- **`mt-store`** carries migration tests against a temporary file and query tests against
  seeded fixtures.
- **`mt-ffi`** carries a round-trip test per published function, so the surface is exercised in
  Rust before either app sees it.
- **`db/tests/sqlite_constraints.sh`** proves the device schema's constraints refuse what they
  should.
- **The apps** carry screen tests, and one round trip each that opens a real encrypted
  database, writes a transaction and reads the balance back out of Rust. Both run on the
  laptop rather than on a device: the XCFramework carries a macOS slice so `swift test` takes
  a second, and the Kotlin tests run on the JVM against the same library through JNA.

The three commands, in the order a clean checkout needs them:

```
tools/bindings.sh         # writes the Swift and the Kotlin from the library itself
tools/ffi-build.sh        # the three Apple slices, assembled into an XCFramework
tools/android-libs.sh     # a .so per ABI, into android/core/src/main/jniLibs
```

Then `cargo test --workspace`, `swift test` in `ios/MoneytrackKit`, and `./gradlew test` in
`android`.

Parser tests are fixtures, not mocks: one file per bank format, with the expected `Candidate`
beside it. When a bank changes its wording, the fix is a fixture and a pattern, and the
regression is caught permanently.

### Keeping two apps honest

At the end of every phase, a parity pass: each screen in that phase exists on Android, the Mac and the iPhone,
the numbers on it come from the same FFI call on both, and the only intentional divergence is
the SMS path and the platform idioms `design/ADAPTIVE.md` prescribes. Divergence found later
than that gets expensive.

---

## 10. Open decisions

1. **How wide the store surface gets.** Every screen-shaped query in Rust is one
   implementation and one more published function; a generic row reader is fewer functions and
   tempts the apps into writing logic. The line in the sand was about thirty, and the Android
   screens have taken the surface past it (§3) — so either the line moves, with a reason, or
   some of the surface folds together before import and backups add more.
2. ~~**UniFFI async arrangement.**~~ Settled: `async_runtime = "tokio"`, which wraps the
   future the foreign side polls in a Tokio context, and the database work runs on
   `spawn_blocking` inside it.
3. **Sync between a person's phone and Mac.** Through a file in their own Drive, merged
   last-write-wins per row (§2). Not scheduled; the first person who uses both will say
   whether it is needed.
4. **Apple's developer account.** Required now: the iPhone app reaches people only through
   the App Store or TestFlight, and the Mac app opens without a warning only if signed with a
   Developer ID and notarised. One paid account (US$99 a year) covers both. Settled as a
   cost; what remains is when to pay it — before the Apple apps reach anyone but us.
5. **The backup file's format and key derivation.** One file both apps write and read, under a
   passphrase-derived key (Argon2id is already the choice made once for passwords). Decided
   when §6 is built.
6. **Rule pack signing** — simple detached signature, or full transparency log? Start simple,
   and only if packs ever ship outside the app.
7. ~~**Does the sit-down case come back?**~~ Settled twice: by
   [decisions/0002-web-first.md](decisions/0002-web-first.md) with a browser, and now by
   [decisions/0004-no-server.md](decisions/0004-no-server.md) with a Mac app.
8. **Working name.** `moneytrack` is a placeholder.
