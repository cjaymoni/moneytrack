---
version: 1
slug: "design-mobile-ledger-html"
primary_target: "design/mobile/ledger.html"
related_targets: ["design/mobile","design/tokens"]
---

Scope: the moneytrack phone app — ledger, checking parsed alerts, quick add, budgets, outlook — on Android (Material 3) and iPhone (iOS 26, Liquid Glass). Visitor mode: Operate.

Audience: people in Ghana tracking cash, MoMo and a bank account. Job: log or confirm a transaction in seconds, then see whether the month holds. Constraints: one-handed on the move, direct sunlight, low-end Android on small screens, and an unhurried evening review. Navigation, sheets, controls and back behaviour stay native on each OS; the world never supplies them.

## Direction contract

THESIS: A ledger whose integrity you can see. It refuses the money-app default (gradient hero balance, account-card carousel, category donut) because that shows a total and hides which rows a person has verified. One continuous threaded list through today is the organising idea.

OWN-WORLD: Banknote security printing. Pale security-paper sage ground (#E8EFE8), green-black ink, an intaglio-green engraved field (#0E4A38) with hypotrochoid guilloche and an iris shift into plum (#5A2770), a windowed gold security thread (#B88A2A), vermilion (#B0301B) for below zero and over cap. Bodoni Moda at its low-contrast optical size for figures only; Hanken Grotesk (Android) and SF Pro (iPhone) for everything else.

STORY: The visitor opens the app, reads their balance and what each account holds, sees two plum alerts at the top of the ledger, confirms them in place, and watches the thread run unbroken down the list into rent and salary below today.

FIRST VIEWPORT: Native status bar over the engraved green field carrying the screen title, an account filter, the balance as a 60px denomination, and a three-column serial line of per-account holdings, closed by a guilloche wave band. Below: the plum waiting group with inline "Add to ledger", then day groups with the gold thread down the left edge, a double-ruled Today line, dotted planned rows. Native navigation bar with the add action as the platform's primary action (FAB on Android; a tab-bar accessory on iPhone).

FORM: Security Thread, candidate 1 of seven grounded directions (cedi security print, kente strip weave, lorry-park signwriting, wax print, Asafo flags, highlife sleeve, painted canoe hull). Shown as the pick against the assigned Painted Hull; the user chose it. seed:4d9a132c197f47c9

SIGNATURE INTERACTION: The thread. Confirming a parsed alert weaves gold thread windows down the row in steps, lifts the plum stub wash, and prints the "Checked" proof. Checked rows carry the windowed thread; hand-typed rows a plain ink line; unchecked rows nothing; planned rows dots. Raises carried from declined challengers: one fixed scale above and below zero on Outlook, budgets lead with what's left, what-if switches instead of a free slider.

FINISH: unreviewed and undocumented is unfinished; the run ends when the finish review passes and DESIGN.md describes what shipped.

Unresolved: whether the iPhone tab-bar accessory for Add survives HIG review against a top-trailing toolbar button.
