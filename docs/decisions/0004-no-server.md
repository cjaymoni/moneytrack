# 0004 — No server: Android, Mac and iPhone apps, each holding its own ledger

**Date:** 2026-12-02
**Status:** accepted
**Supersedes:** [0002-web-first.md](0002-web-first.md) and
[0003-server-inbox.md](0003-server-inbox.md)

## The decision

There is no hosted server and no browser client. `crates/server`, `web/`, `db/postgres/` and
the tools that ran them are removed; git history keeps them.

The product is three native apps from two codebases, each app with its own encrypted SQLite
ledger through `mt-store`:

- **Android**, in Jetpack Compose — the app that already exists and is closest to complete.
- **macOS and iPhone**, from one SwiftUI codebase, built together. The Mac takes the place
  the browser held: the sit-down screen for importing a statement, reviewing a month and
  setting budgets. The iPhone is the phone app for people without Android, with everything
  but SMS capture, which iOS does not allow.

Nothing a person records leaves their device unless they send it somewhere themselves.
Reports and backups are files they save: on the device, or in their own Google Drive.

## Why

**Cost.** A server is a machine to rent, patch, back up and watch, for as long as anyone uses
the app. Without one, the running cost of the product is zero.

**Other people's records stop being in our care.** 0002 named what a hosted ledger costs and
said it was not technical: we would be a data controller in fact, with registration under
Ghana's Data Protection Act, encryption at rest, backups restored from for real, and deletion
and export as working features before the second person signed up. With no server, almost
all of that falls away. Deletion is "erase everything" on the device, export is the backup
file, and the Play Data safety form can say nothing is collected.

**The SMS case gets stronger.** Google grants the SMS money-management exception on condition
that parsing stays on the handset and only a confirmed transaction may leave it. Now nothing
leaves it at all.

**Why a Mac app rather than keeping the web.** Without a server the browser client has
nothing behind it. Keeping it would mean rebuilding its data layer to run in the browser —
the core and the store compiled to WASM, SQLite kept by the browser — and that brings back
the objection 0002 raised: clearing site data deletes the ledger. A Mac app keeps its file
where files are kept, and costs little at the Rust level, because `tools/ffi-build.sh`
already builds a macOS slice (it was added so `swift test` runs on the laptop).

**Why the iPhone alongside the Mac rather than after it.** The Swift package, the iPhone
slices and an iPhone app that opens a real ledger already exist from phase 1a, and SwiftUI
draws both from one set of views. Building the two together costs little more than building
the Mac alone, and it keeps the iPhone from becoming the screen that is always a phase
behind.

## What it costs

**A person's devices do not share a ledger.** Each is separate. Someone who records on the
phone and reviews on the Mac sees two different sets of rows. This is the biggest loss and it
is accepted for now. A later sync between a person's own devices could go through a file in
their own Drive rather than through a server — `crates/sync` was always planned with its
transport behind a trait — and the device schema keeps its `dirty` and `server_seq` columns
so that path stays open. No date is set for it.

*Update, 2026-12-02:* now scheduled, as phase C in [PLAN.md](../PLAN.md) — after backups,
before the Apple apps — and widened from one person's devices to two people sharing a ledger,
still through a Drive folder they hold and with no server.

**A lost phone loses the ledger unless there is a backup.** The ledger file cannot simply be
copied: it is encrypted under a key wrapped by the Android Keystore (`LedgerKey.kt`), and on
the Mac it will be in the Keychain, so a copy opens on no other device. A backup has to be
its own file, encrypted under a passphrase the person chooses, that restores onto a new
device. This makes backup a near-term feature rather than a nice extra, and the app should
remind people to make one.

**Rule packs ship inside the app.** A new bank's format arrives with an app update. If that
proves too slow, a signed file on free static hosting can carry packs between releases
without becoming a server.

**Apple's developer account is no longer optional.** An iPhone app reaches other people
only through the App Store or TestFlight, and both need Apple's paid developer account
(US$99 a year). The same account signs and notarises the Mac app, which otherwise makes macOS
warn the person and open only by right-clicking. Without it, the iPhone app runs only on our
own phones, from Xcode, and a free signing lapses after seven days. This is the one running
cost the product keeps.

## Saving reports and backups

Two steps, and the first needs no Google integration at all:

1. **Through the system's own save dialog.** On Android, the storage picker lists Google Drive
   whenever the Drive app is installed. On the Mac, Google Drive for desktop appears as an
   ordinary folder in the save panel. On the iPhone, the Files picker lists Google Drive as a
   location once the Drive app is installed. So "Save report" (the insights as PDF or CSV),
   "Back up" (the encrypted file) and "Restore from a file" reach the device and the person's
   Drive with no sign-in and no OAuth client.
2. **Automatic backups to Drive, later and optional.** This one needs Google sign-in with the
   `drive.file` permission, which lets the app see only files it created. Asking for that
   rather than wider Drive access keeps the app out of the paid security assessment Google
   requires for restricted Drive permissions.

## What changes in the code

- The statement inbox moves back onto the device, which already has an `inbox_items` table
  accepting `csv` and `ofx` along with `sms` and `receipt`. Import and review are built in
  each app over `mt-store`, using the parsers already in `mt-core`'s `ingest`.
- `crates/core/tests/schema_agreement.rs` checks the one SQLite schema against the core. The
  checks that compared two schemas, or guarded the server's inbox and tenant keys, are gone.
- `UserId` and the sync stamps stay in `mt-core` for now: removing them is a separate change
  with its own review, and nothing about them is wrong while nothing reads them.

## What would make this wrong

If people need their phone and their Mac to show the same money — and the first person who uses
both will say so — sync through a file in their own Drive moves up the order.

If people do not make backups and lose ledgers with their phones, the reminder is not enough
and automatic Drive backup has to come sooner.
