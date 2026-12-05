# moneytrack (working name)

Personal income and spending tracker: an Android app, and a Mac and iPhone app from one
SwiftUI codebase, each carrying its own encrypted copy of the ledger, with MoMo and bank SMS
captured on Android. Intended for publication, not just personal use.

There is no server. Nothing a person records leaves their device unless they save a report or
a backup somewhere themselves — on the device, or in their own Google Drive. Each device holds
its own ledger; they do not share one. The browser client and the server it ran on
were built, then retired on 2026-12-02; the reasons are in
[docs/decisions/0004-no-server.md](docs/decisions/0004-no-server.md), and the code is in git
history.

The thinking so far:

- [docs/PLAN.md](docs/PLAN.md) — what it does, in what order, and what will bite.
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — how it is put together and why.
- [docs/decisions/](docs/decisions/) — the decisions that reversed something, argued on their
  own terms.
- [docs/SCHEMA.md](docs/SCHEMA.md) — the data model, and how the Rust types and the database
  schema are kept in agreement.
- [docs/SCHEMA-DIAGRAM.md](docs/SCHEMA-DIAGRAM.md) — the same thing as diagrams.

Built so far:

- `crates/core` — money, ids, enums and the row types, plus the rules that turn rows into
  answers: the balance walk, the categorisation ladder, recurrence expansion, duplicate
  scoring, budget evaluation, the category breakdown, the outlook, reconciliation and the
  CSV/OFX statement parsers.
- `crates/store` — the device database: the SQLite schema in `db/sqlite/` is what it runs,
  encrypted with SQLCipher, with the repositories, the balance queries and the change bus the
  screens re-query on.
- `crates/ffi` — the published surface, over UniFFI. One handle crosses, the store;
  everything else is values.
- `android/` — the Compose app, on the encrypted ledger on the phone: the ledger through a
  TODAY rule into the rows still expected, a full-screen entry that suggests a category as the
  label is typed, accounts, categories, insights (spending by category, trends and the
  forecast), budgets, repeating rows with "Mark as paid", "Balance wrong? Correct it", and
  sorting uncategorised rows into categories with a rule learned for next time, importing a
  CSV or OFX statement into an inbox to check line by line, Settings, saving a month's or a
  year's report as a PDF or CSV, backing up to a passphrase-locked file and restoring from it,
  and erasing everything.
  `./gradlew test` runs its screens' logic on the JVM against the real Rust.
- `ios/` — the Swift package over the XCFramework, and an app that opens a real encrypted
  ledger and reads a balance back out of Rust. The Mac and iPhone app will be built here,
  one set of SwiftUI views with a target for each; the framework already carries both.

Next, in order: a ledger two people can share, through a Google Drive folder and with no
server; then the Mac and iPhone app together. See the phasing in [docs/PLAN.md](docs/PLAN.md).

`cargo test --workspace` covers the Rust, `db/tests/` covers the database constraints, and
each app has a round trip that runs on the laptop rather than on a device.

## Building it

Nothing generated or built is in source control, so a clean checkout runs three scripts:

```sh
tools/bindings.sh         # writes the Swift and the Kotlin from the library itself
tools/ffi-build.sh        # the Apple slices (iOS, simulator, macOS), assembled into an XCFramework
tools/android-libs.sh     # a .so per ABI
```

Then `cargo test --workspace`; `swift test` in `ios/MoneytrackKit`, or open
`ios/Moneytrack.xcodeproj`; `./gradlew test` in `android`, or open that folder in Android
Studio. Android needs `android/local.properties` pointing at the SDK.

Decided: a Rust core and store; native UIs, SwiftUI and Jetpack Compose; no server; integer
minor units for money; on-device SMS parsing; and pending transactions as the forecast.
