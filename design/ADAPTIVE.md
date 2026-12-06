# Adaptive mapping

Platform is `adaptive`: Material 3 on Android, HIG on iPhone (iOS 26, Liquid Glass). The
Security Thread world lends **type, palette, density and one signature move**: the gold
thread that runs down every checked row. It does not lend navigation, control shape,
sheet behaviour, gestures or system motion.

The `.mt-*` classes in `tokens/app.css` are painted stand-ins so the HTML references read
as real screens. They are **not** a component library to port. Every row below says what
the two native builds use instead: Jetpack Compose on Android, SwiftUI on iPhone. The
iPhone references live in `mobile/iphone/` and show the iOS column with Liquid Glass.

| Job | Android (Material 3) | iPhone (HIG, Liquid Glass) | What the world contributes |
|---|---|---|---|
| Screen context | Top app bar sitting on the engraved note field | Large title over the note field, collapsing to an inline title in a glass toolbar on scroll | The note field (green, guilloche, iris shift to plum) as **content**, not chrome |
| Sections | Navigation bar, 4 destinations | Floating glass tab bar, 4 tabs; labels monochrome | Selected-tab tint in note green; the waiting count badge in plum. Material Symbols on Android, SF Symbols on iPhone, never one set on both |
| Adding an entry | FAB, the screen's one primary action, opening a full-screen destination | Tab-bar bottom accessory ("New entry", plus the "to check" count that scrolls to the waiting group), opening a large-detent sheet with Cancel and a prominent Save | Note-green fill on the one primary action; the FAB carries a short thread stripe |
| Confirming a parsed alert | "Add to ledger" inline in the waiting stub; swipe action on the row too | Same inline button, plus a leading swipe action | The thread weaving in |
| Fixing a wrong guess | "Edit" opens Check alert as a full-screen destination | "Edit" opens Check alert as a medium-detent sheet | The alert printed as a note; seal buttons for categories |
| After confirming | The row updates in place; a snackbar offers Undo | The row updates in place; undo lives in the row's swipe | The "Checked" proof word printing |
| Changing or deleting an entry | Tapping a row opens the entry destination filled in ("Change entry"), its account fixed and Move left out; "Delete entry" sits under Save and asks in a dialog. A move opens its own sheet; a balance correction offers only "Undo correction" | Tapping a row opens the entry sheet filled in, same rules; "Delete entry" at the foot asks in a confirmation dialog. Long press adds Change… and Delete… as a context menu | Nothing beyond the entry form's own look |
| Choosing a category | Seal buttons painted on Material outlined cards | Seal buttons in the content layer | Engraved ring and Bodoni initial |
| Direction (out / in / move) | Segmented button | Segmented control | Nothing beyond palette |
| What-ifs | Material switches | Inset grouped list with system switches, tinted note green | Nothing beyond tint |
| Back | System Back and predictive back; never trapped | Left-edge swipe back; never disabled or overlaid | Nothing |
| Shape | Material 3 corner tokens | HIG concentric corners; glass controls are capsules and circles | Nothing on controls. `--mt-r-*` is for painted surfaces only: the waiting stub, the note being checked |
| Type | Hanken Grotesk through the M3 type roles, in `sp` | SF Pro through the text styles, following Dynamic Type | Bodoni Moda for figures only, at the low-contrast optical size |
| Elevation and material | Tonal surface levels | Liquid Glass on the functional layer only (bars, toolbar buttons, sheets, accessory). Never on rows, stubs, notes or the field | Nothing hand-rolled |
| Motion | Material container transform, shared-axis, fade-through | System push, sheet rise, glass morph | The thread weave only, behind the system reduce-motion setting |

## Liquid Glass on iPhone

- **Two layers.** The note field, the ledger rows, the waiting stubs and the charts are
  content: they scroll under the glass. Glass is only on the tab bar, the bottom accessory,
  toolbar buttons and sheets.
- **Regular variant everywhere.** The note field is busy linework, so clear glass would cost
  legibility. Labels on glass stay monochrome and must hold 4.5:1 at the resting scroll
  position, with the green field directly under the toolbar.
- **One tinted control on glass per view.** Note green on the glass layer is spent on the
  primary action (Save in a sheet) and the selected tab's symbol. The inline "Add to ledger"
  buttons are content, not glass, and keep their fill.
- **Scroll edge effect** under the top toolbar instead of a painted bar background.
- **Reduce Transparency** swaps glass for opaque `--mt-surface` fills; **Increase Contrast**
  adds a 1px `--mt-ink-3` edge to every glass shape; **Reduce Motion** drops the weave
  and the glass morph and shows the settled thread.
- Standard SwiftUI components pick the material up on their own. `glassEffect` is only for the
  bottom accessory if it needs custom content.

## Fixed obligations

- Touch targets: 48×48 dp on Android, 44×44 pt on iPhone, at least 8 dp apart. Build to 48.
- Type follows the system size setting on both platforms. Nothing that carries state goes
  below 11 pt / 11 sp, including the "Checked" proof word (12px).
- Fonts ship as app assets: Bodoni Moda and Hanken Grotesk are bundled on Android, Bodoni
  Moda on iPhone (UI text is SF Pro). The Google Fonts links exist only in the HTML.
- The thread is drawn, not imaged: a repeating gold window pattern, 5 wide, 9 on and 6 off,
  with a 1.5 highlight on its leading edge. Compose `drawBehind`, SwiftUI `Canvas` or a
  `Path` stroke with a dash pattern.
- Guilloche is generated from the hypotrochoid in `tokens/guilloche.js`; port the function,
  don't ship SVG.
- Dark is a first-class scheme on both platforms, tested, not inverted.
- SMS capture and everything it implies (the waiting group, the plum badge) exists on
  Android only. On iPhone, the waiting group holds imported statement rows and receipt
  captures awaiting a check, so the thread still means the same thing.

## Open

- Haptics on the weave: likely a light impact per thread window (seven), or one soft impact
  at the end. Not yet specified.
- Whether the iPhone bottom accessory for "New entry" passes HIG review against a
  top-trailing toolbar button. The accessory keeps adding within thumb reach, which the
  one-handed scene needs; the toolbar button is the safer read of the guidelines.
- Hanken Grotesk has no ɔ, ɛ or ₵. On Android those glyphs fall back to the system face
  mid-word, which Archivo avoided. Options: a grotesque that covers them, or a fallback
  family pinned to one that matches Hanken's weight.
- The Android build keeps the app's own structure where the references differ: the bar is
  Ledger, Insights, Budgets, Repeating rather than Ledger, Outlook, Budgets, You; waiting
  lines stay on the Inbox screen as plum stubs rather than heading the ledger; and the weave
  plays on the ledger for rows checked since it was last shown, not in place on the stub.
  Bringing the waiting group and its badge onto the ledger needs the inbox count on the
  ledger's read. With no Outlook tab, the what-if switches sit once at the top of Insights →
  Forecast and redraw every account below them; Move picks its account from a radio list in
  place of the category chips, as the entry is a full screen rather than a sheet.
- The iPhone build follows `design/mobile/iphone` with these gaps. The what-if switches are
  the ones `mt-core` suggests for this ledger (pay after payday, pause one repeating payment,
  spend less a day), so a ledger with nothing planned shows none; the planned rows follow as
  a second inset list the reference does not have. Move only offers accounts in the same
  currency, since a transfer never converts. The walk steps on each planned row rather than
  sloping day by day, because the core walks rows, not daily spending. New entry takes no label and no date: it
  writes now, under the category's name. The budgets period control holds the current
  period only. "All accounts" adds up the accounts kept in the leading currency; Outlook's
  hatching keeps the 10pt gap chosen for Android rather than the reference's 4. The
  references draw no screens for setting a budget, repeating payments, categories or
  statement import, so on iPhone these are plain grouped forms on paper: a new budget from
  the "+" beside the period control (tapping a budget changes or removes it), Repeating and
  Categories pushed from You → Setting up, and Import a statement from the same group and
  from the ledger's "…" menu. Import starts from the mapping the account last used when its
  dates read in the file, and guesses afresh when they don't. New entry keeps amount, seal,
  save as the fast path, with what it was, who with, the day and "still to happen" as
  quiet rows under the seals. Correcting a balance sits in the ledger's "…" menu. With no
  Insights tab on iPhone, spending by category, money over time and report export sit under
  You → Looking back, and Sort into categories under Setting up; Outlook already holds the
  forecast. Reports go out through the share sheet; backups through the save dialog, which
  is the one that says the file was saved.
