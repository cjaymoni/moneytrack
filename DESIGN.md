---
name: moneytrack
description: A ledger whose integrity you can see. Banknote security printing, with a gold thread down every row a person has checked.
colors:
  paper: "#E8EFE8"
  surface: "#F5F8F4"
  sunk: "#D9E3DA"
  ink: "#0A1D16"
  ink-2: "#2C463B"
  ink-3: "#486156"
  ink-future: "#465C52"
  rule: "#C5D3C8"
  rule-strong: "#74897B"
  note: "#0E4A38"
  note-2: "#13604A"
  on-note: "#F2F6EE"
  on-note-2: "#C4D9CC"
  income: "#0E6A43"
  plum: "#5A2770"
  plum-wash: "#ECE2F0"
  plum-edge: "#9D78AE"
  gold: "#B88A2A"
  gold-hi: "#E2BC5E"
  gold-text: "#775310"
  vermilion: "#B0301B"
  chart-in: "#0E6A43"
  chart-out: "#5E6F8C"
  backdrop: "#D3DDD5"
  paper-dark: "#0B1511"
  surface-dark: "#121F19"
  sunk-dark: "#1A2A23"
  ink-dark: "#E9F0EA"
  ink-2-dark: "#B7C7BD"
  ink-3-dark: "#8FA397"
  ink-future-dark: "#95A89C"
  rule-dark: "#22342B"
  rule-strong-dark: "#5A7064"
  note-dark: "#0D3A2C"
  note-2-dark: "#155642"
  on-note-2-dark: "#A9C6B5"
  income-dark: "#5CD39A"
  on-income-dark: "#04140D"
  plum-dark: "#D2A6E4"
  plum-wash-dark: "#251A2C"
  plum-edge-dark: "#7E5A92"
  gold-dark: "#C99A38"
  gold-hi-dark: "#EBC873"
  gold-text-dark: "#E3BF6A"
  vermilion-dark: "#FF7A5E"
  chart-in-dark: "#5CD39A"
  chart-out-dark: "#9AABC8"
  backdrop-dark: "#050A08"
typography:
  amount-entry:
    fontFamily: "Bodoni Moda, Didot, Georgia, serif"
    fontSize: "4.75rem"
    fontWeight: 800
    lineHeight: 0.95
    letterSpacing: "-0.025em"
    fontFeature: "tabular-nums lining-nums"
    fontVariation: "'opsz' 11"
  amount-hero:
    fontFamily: "Bodoni Moda, Didot, Georgia, serif"
    fontSize: "3.75rem"
    fontWeight: 800
    lineHeight: 0.95
    letterSpacing: "-0.02em"
    fontFeature: "tabular-nums lining-nums"
    fontVariation: "'opsz' 11"
  amount-lg:
    fontFamily: "Bodoni Moda, Didot, Georgia, serif"
    fontSize: "3.375rem"
    fontWeight: 800
    lineHeight: 1
    letterSpacing: "-0.02em"
    fontFeature: "tabular-nums lining-nums"
    fontVariation: "'opsz' 11"
  amount-md:
    fontFamily: "Bodoni Moda, Didot, Georgia, serif"
    fontSize: "1.625rem"
    fontWeight: 800
    letterSpacing: "-0.01em"
    fontFeature: "tabular-nums lining-nums"
    fontVariation: "'opsz' 11"
  keypad:
    fontFamily: "Bodoni Moda, Didot, Georgia, serif"
    fontSize: "26px"
    fontWeight: 700
    fontVariation: "'opsz' 11"
  amount:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "1.03125rem"
    fontWeight: 700
    letterSpacing: "-0.005em"
    fontFeature: "tabular-nums lining-nums"
  currency:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "18px"
    fontWeight: 700
    letterSpacing: "0.04em"
  title:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "1.1875rem"
    fontWeight: 700
    letterSpacing: "-0.005em"
  row-label:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.96875rem"
    fontWeight: 600
    lineHeight: 1.25
  body:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.90625rem"
    fontWeight: 400
    lineHeight: 1.4
  body-sm:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 600
    lineHeight: 1.4
  proof:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.75rem"
    fontWeight: 700
    letterSpacing: "0.02em"
  micro:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.75rem"
    fontWeight: 600
  floor:
    fontFamily: "Hanken Grotesk, system-ui, -apple-system, Segoe UI, sans-serif"
    fontSize: "0.6875rem"
    fontWeight: 800
  ios-large-title:
    fontFamily: "-apple-system, SF Pro Display, system-ui, sans-serif"
    fontSize: "34px"
    fontWeight: 700
    lineHeight: 1.1
    letterSpacing: "-0.01em"
rounded:
  sm: "10px"
  md: "14px"
  lg: "22px"
  pill: "999px"
spacing:
  c1: "4px"
  c2: "8px"
  c3: "12px"
  c4: "16px"
  c5: "20px"
  c6: "24px"
  c8: "32px"
  c10: "40px"
  gutter: "20px"
  thread-x: "26px"
  text-x: "52px"
  target-gap: "8px"
  target-ios: "44px"
  target-android: "48px"
  target: "48px"
components:
  button-note:
    backgroundColor: "{colors.note}"
    textColor: "{colors.on-note}"
    typography: "{typography.row-label}"
    rounded: "{rounded.pill}"
    padding: "0 18px"
    height: "48px"
  button-note-dark:
    backgroundColor: "{colors.income-dark}"
    textColor: "{colors.on-income-dark}"
  button-line:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    typography: "{typography.row-label}"
    rounded: "{rounded.pill}"
    padding: "0 18px"
    height: "48px"
  button-line-hover:
    backgroundColor: "{colors.sunk}"
    textColor: "{colors.ink}"
  button-disabled:
    backgroundColor: "{colors.sunk}"
    textColor: "{colors.ink-3}"
    rounded: "{rounded.pill}"
    height: "48px"
  chip:
    backgroundColor: "transparent"
    textColor: "{colors.on-note}"
    rounded: "{rounded.pill}"
    padding: "0 12px 0 14px"
    height: "40px"
  row-waiting:
    backgroundColor: "{colors.plum-wash}"
    textColor: "{colors.ink}"
    rounded: "{rounded.md}"
    padding: "12px 12px 12px 40px"
  checknote:
    backgroundColor: "{colors.note}"
    textColor: "{colors.on-note}"
    rounded: "{rounded.lg}"
    padding: "18px 18px 16px 34px"
  seal-button:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.ink}"
    typography: "{typography.body-sm}"
    rounded: "16px"
    padding: "8px 4px"
    height: "80px"
  fab:
    backgroundColor: "{colors.note}"
    textColor: "{colors.on-note}"
    rounded: "{rounded.lg}"
    size: "64px"
  nav-badge:
    backgroundColor: "{colors.plum}"
    textColor: "#FFFFFF"
    typography: "{typography.floor}"
    rounded: "9px"
    height: "18px"
  switch:
    backgroundColor: "{colors.rule-strong}"
    rounded: "16px"
    width: "52px"
    height: "32px"
  switch-on:
    backgroundColor: "{colors.note}"
  error-box:
    backgroundColor: "transparent"
    textColor: "{colors.ink-2}"
    rounded: "{rounded.md}"
    padding: "14px 16px"
---

# Design System: moneytrack

## Overview

**Creative North Star: "The Security Thread"**

moneytrack is drawn as banknote security printing. A pale sage security paper carries green-black ink; the top of the main screens is an engraved intaglio-green field with hypotrochoid guilloche and an iris shift into plum in its top-right corner; and a windowed gold security thread runs down the left edge of the ledger. On a banknote the thread is the thing you hold up to the light to know the note is real. Here it marks the rows a person has actually checked, and it breaks where nobody has. That is the whole idea: a money app that shows which numbers you have verified, instead of a gradient total, an account carousel and a category donut.

The world lends type, palette, density and one signature move. It does not lend navigation, control shapes, sheets, gestures or system motion; those stay native on each OS. Android leans Material 3 with Hanken Grotesk as the interface face; iPhone is iOS 26 with SF Pro and Liquid Glass on the functional layer only. The per-OS mapping lives in `design/ADAPTIVE.md` and is authoritative; this file does not repeat it. The `.mt-*` classes in `design/tokens/app.css` are painted stand-ins for the HTML references, not a component library to port.

Density is a working ledger's: one continuous threaded list through today, 66px rows, day groups with their totals, planned rows below a double-ruled Today line. Everything is tuned for four scenes: one-handed on the move, direct sunlight, a low-end Android on a small screen, and an unhurried evening review in the dark scheme. All figures, merchants and dates in the references are invented sample data. There are no users.

**Key Characteristics:**
- One threaded ledger, history and plan in a single list, with today as a double rule.
- Gold thread windows mean checked; a plain ink line means typed by hand; a plum dashed stub means waiting for your check; dots mean planned.
- Bodoni Moda for figures, always at the low-contrast optical size; a grotesque for every word.
- Engraved linework (guilloche, hatching, seals) generated from one hypotrochoid, never imaged.
- Every mark colour has one job. Contrast is measured, and holds in sunlight.
- One authored motion, the weave, behind reduced motion.

## Colors

Security paper and green-black ink, one engraved green field, and four marks that each mean exactly one thing.

### Primary

- **Intaglio Green** (`note`, #0E4A38; dark #0D3A2C): the engraved field behind the screen title, balance and serial line, the note being checked, and the fill of the one primary action (Add to ledger, Save, the FAB). Its lit corner is **Field Highlight** (`note-2`, #13604A), the start of the field's 160° gradient. In the dark scheme the primary action fills with `income-dark` instead, because a dark-green button on dark-green paper would vanish.
- **Note Paper Text** (`on-note`, #F2F6EE) and **Engraved Mist** (`on-note-2`, #C4D9CC; dark #A9C6B5): primary and secondary text on the field. Engraved Mist holds 6.88:1 on the field and also strokes the guilloche.

### Secondary

- **Money-In Green** (`income`, #0E6A43; dark #5CD39A): money in, always paired with a `+`. 5.68:1 on paper.

### Tertiary

- **Awaiting Plum** (`plum`, #5A2770; dark #D2A6E4): something waiting for your check (the waiting group heading, the count badge) and the even-pace tick on budgets. 9.16:1 on paper. Its stub ground is **Plum Wash** (#ECE2F0) and its dashed edge **Plum Edge** (#9D78AE). Plum also tints the iris shift in the field's corner.
- **Thread Gold** (`gold`, #B88A2A; dark #C99A38) with **Thread Highlight** (`gold-hi`, #E2BC5E): the security thread, the focus ring and the entry caret. Graphic only.
- **Proof Gold** (`gold-text`, #775310; dark #E3BF6A): the "Checked" proof word. 5.92:1 on paper.
- **Vermilion** (`vermilion`, #B0301B; dark #FF7A5E): below zero, past a cap, and errors. 5.46:1 on paper.

### Neutral

- **Security Paper** (`paper`, #E8EFE8; dark #0B1511): the page. Dark is deep green paper, not an inversion.
- **Raised Paper** (`surface`, #F5F8F4): navigation bar, seal buttons, opaque fallback for glass.
- **Recessed Paper** (`sunk`, #D9E3DA): empty budget tracks, pressed states, skeletons, disabled buttons.
- **Green-Black Ink** (`ink`, #0A1D16): text and figures. **Meta Ink** (`ink-2`, #2C463B) for secondary text. **Quiet Ink** (`ink-3`, #486156) for day totals, captions and the currency mark, 5.75:1 on paper.
- **Planned Ink** (`ink-future`, #465C52): labels and amounts on planned rows, 6.16:1 on paper.
- **Hairline** (`rule`, #C5D3C8): row dividers and section rules. **Control Stroke** (`rule-strong`, #74897B): outlined buttons, the direction toggle, switch tracks, planned-row dots; 3.2:1 on paper light, 3.48:1 dark.
- **Chart In / Chart Out** (#0E6A43 / slate #5E6F8C): money in and money out on Insights charts only, never text, always with a key and the numbers.
- **Backdrop** (#D3DDD5): outside the device frame in the HTML references. No role in the app.

Every text pairing in the dark scheme measures 6.3:1 or better against dark paper.

### Named Rules

**The One Job Rule.** Plum means waiting for your check, and the even-pace tick. Gold means checked. Vermilion means below zero, past a cap, or an error. None of them is ever used for decoration or for a second meaning.

**The Gold Is Not Text Rule.** `gold` and `gold-hi` are graphic: thread, caret, focus ring. Any gold word is set in `gold-text`.

**The Spending Is Not An Error Rule.** Money out is ink in the ledger and slate in charts. Vermilion is kept for real trouble.

**The Colour Not Opacity Rule.** A quieter state gets its own measured colour (`ink-future`, `ink-3`), never a transparency over ink.

## Typography

**Figure Font:** Bodoni Moda (with Didot, Georgia), variable, pinned at `opsz` 11
**Interface Font, Android:** Hanken Grotesk (with system-ui)
**Interface Font, iPhone:** SF Pro through the system text styles (`-apple-system`)

**Character:** a banknote's denomination against a plain working grotesque. Bodoni gives the big numbers their engraved, printed weight; the grotesque carries every word so nothing decorative slows reading.

### Hierarchy

- **Amount Entry** (Bodoni 800, 4.75rem/76px, 0.95, -0.025em): the figure being typed on New entry (72px on iPhone).
- **Amount Hero** (Bodoni 800, 3.75rem/60px, 0.95, -0.02em): the balance on the Ledger field, what's left on Budgets.
- **Amount Large** (Bodoni 800, 3.375rem/54px, 1): Outlook's lowest point. The note being checked sets 58px (46px on iPhone).
- **Amount Medium** (Bodoni 800, 1.625rem/26px): a budget's left-over or overspend.
- **Keypad** (Bodoni 700, 26px): the digits on the Android keypad. On iPhone the system decimal pad stands in.
- **Amount** (Hanken 700, 1.03125rem/16.5px, tabular): ledger row amounts, right-aligned. Row figures stay in the interface face.
- **Currency** (Hanken 700, 18px, +0.04em, `ink-3`): the GH₵ beside a figure. Its smaller kin `of` ("left of 2,050") is Hanken 600 17px.
- **Title** (Hanken 700, 1.1875rem/19px): the screen name in the top bar. iPhone uses the 34px large title.
- **Row Label** (Hanken 600, 0.96875rem/15.5px, 1.25): who the money went to or came from. Button labels sit at 15px 700.
- **Body** (Hanken 400, 0.90625rem/14.5px, 1.4): explanatory text, held to about 34ch.
- **Body Small** (Hanken 600, 0.8125rem/13px): row subs, day totals, captions, the budget foot.
- **Proof** (Hanken 700, 0.75rem/12px, +0.02em, `gold-text`): the "Checked" word. "By hand" is 600, `ink-3`, untracked.
- **Floor** (0.6875rem/11px): the count badge. Nothing that carries state goes below it.

Sizes are in rem so text follows the reader's size setting; the apps use `sp` on Android and Dynamic Type on iPhone.

### Named Rules

**The Low-Contrast Cut Rule.** Bodoni Moda is set only at `opsz` 11. The high-contrast optical sizes lost their hairlines in sunlight: the minus sign and the 4 disappeared.

**The Grotesque Minus Rule.** A leading minus on a Bodoni figure is set in the interface face (`.sign`, Hanken on Android, SF Pro on iPhone), because Bodoni's minus is a hairline. Use the true minus sign (−), never a hyphen.

**The Figures Only Rule.** Bodoni is for figures. Its one other use in the app is the single initial inside a category seal. Words, labels and headings are always the interface face.

## Layout

A 390px-wide phone frame (393px for iPhone references) on a 4px cell (`c1`–`c10`), with a 20px gutter. The ledger is the organising grid: the thread column is centred 26px from the left edge (`thread-x`) and row text starts at 52px (`text-x`), so the thread always has its own lane and dividers start where text starts. Day group heads align to the same 52px line.

The Ledger's first viewport: status bar over the engraved field carrying the title and an account chip, the balance at 60px, a three-column serial line of per-account holdings separated by thin Engraved Mist rules, and a 22px guilloche wave band closing the field. Below it, one scroll region: the waiting group first, then day groups newest first, then the Today double rule and planned rows. The bottom 104px is reserved for the navigation bar and FAB.

Budgets lead with what's left (a hero figure on the field), then each budget worst first. Outlook puts the low point and a plain sentence first, the engraved walk second, the what-ifs third.

Touch targets are 48×48 on Android and 44×44 on iPhone, at least 8px apart; references build to 48. Primary actions sit in a bottom dock or the FAB, within thumb reach.

## Elevation & Depth

Mostly flat paper with tonal layers: `surface` raises, `sunk` recesses, and hairline rules divide. Shadows are rare and always offset plus blur, never a glow.

### Shadow Vocabulary

- **Lift 1** (`box-shadow: 0 1px 2px rgba(10,29,22,.08), 0 2px 8px rgba(10,29,22,.06)`): a small raised element.
- **Lift 2** (`box-shadow: 0 2px 4px rgba(10,29,22,.10), 0 8px 22px rgba(10,29,22,.12)`): the FAB.
- Dark: the same geometry in black at .3–.45 alpha.

On Android, elevation is Material's tonal surface levels. On iPhone, depth is Liquid Glass, and only on the functional layer: tab bar, bottom accessory, toolbar buttons and sheets. The engraved field, rows, stubs, notes and charts are content and scroll under the glass.

### Named Rules

**The Glass Is Furniture Rule.** Liquid Glass never sits on content. Rows, waiting stubs, the note field and charts stay paper and ink.

**The No Halo Rule.** Depth is offset plus blur. No coloured glows, no zero-offset blur rings.

## Shapes

Soft painted blocks and native controls. Painted surfaces use the world's radii: 10px small blocks, 14px for the waiting stub, error box and seal-scale elements, 22px for the note being checked and the FAB, pills for buttons, chips and the direction toggle. Native controls keep their platform's corners: Material 3 shape tokens on Android, HIG concentric corners and capsules on iPhone.

The recurring silhouettes are engraved, not filled. Guilloche rosettes, the wave band, seal rings and cap pins are all one hypotrochoid (`design/tokens/guilloche.js`), stroked at 0.6–0.8 in Engraved Mist on the field or in ink on paper. Budget spend is engraved hatching at 115°; overspend adds a 65° vermilion cross-hatch. The Today line is a 5px double rule in ink with a small seal at its left end.

## Components

### Buttons

Pill-shaped and decisive.
- **Shape:** full pill (999px), 48px tall, 0 18px padding, Hanken 15px 700.
- **Primary (Note):** `note` fill, `on-note` text. In dark it fills with `income-dark` and near-black text. One per view.
- **Line:** transparent, 1px `rule-strong` stroke, ink text. Inside a waiting stub the stroke becomes `plum-edge`.
- **Hover / Focus:** Note brightens; Line fills `sunk`. Focus everywhere is a 2.5px gold outline, 2px offset.
- **Disabled:** `sunk` fill, `ink-3` text, with a label that says why ("Type an amount").

### Chips

- **Style:** 40px pill, 1px stroke at 45% of the current colour, 14px 600 text with an 18px chevron. Used for the account filter, month and date range on the field.
- **State:** hover fills 10% of the current colour.

### Seal buttons

Category choice. 80px tall, 16px corners, `surface` fill, 1px `rule` stroke, four to a row. Each carries a 34px engraved ring with a Bodoni initial and a 13px label. Selected: `note` stroke, a 1.5px inset `note` ring and a 10% note tint; the ring strokes in note green.

### Inputs

- **Direction toggle:** three 44px pills (Money out, Money in, Move), `rule-strong` stroke; the pressed one fills ink with paper text. Native segmented controls in the apps.
- **Keypad:** a 3×4 grid of 52px keys with hairline dividers and Bodoni digits; the pressed key fills `sunk`. A 3px gold caret blinks beside the entry figure.
- **Switches:** 52×32 track in `rule-strong`, note green when on (income green in dark). Native switches in the apps.

### Navigation

A four-destination bar (Ledger, Outlook, Budgets, You) on `surface` with a top hairline. Labels 12px 600 `ink-3`; the current one is ink 800 with a 60×32 indicator tinted 16% note green. The waiting count is a plum badge at the 11px floor. On Android the FAB (64px, 22px corners, Lift 2) carries a short gold-hi thread stripe on its left. On iPhone it is a floating glass tab bar with a bottom accessory; see ADAPTIVE.md.

### Rows and states

- **Ledger row:** 66px minimum, label over sub, amount right. Money in is `income` with a `+`.
- **Waiting stub:** a row on `plum-wash`, 14px corners, inset 12px, with a 2px dashed `plum-edge` stub (3 on, 4 off) at 14px. Its confirm line holds the guess ("As Fuel"), Edit, and Add to ledger.
- **Planned row:** 2px dotted line in `rule-strong` (2 on, 4 off); label and amount in `ink-future`.
- **Error:** 1.5px vermilion border, 14px corners, a vermilion headline and a retry. Empty states centre a 56px seal and a sentence about what will appear. Skeletons are 12px `sunk` bars.

### The note being checked

The alert printed as a note: the engraved field in a 22px-cornered card with its own rosette, the counterparty, the figure, a facts list (From, When, Ref) and a proof line in `gold-hi`. Before confirming, its edge is a dashed mist stub; after, a gold thread scaled to the card (6px wide, 10 on and 6 off, 2px highlight).

### The Security Thread (signature)

Drawn down the thread column of every row:
- **Checked:** gold windows 5px wide, 9 on and 6 off, with a 1.5px `gold-hi` highlight on the leading edge, and the "Checked" proof word in the sub.
- **By hand:** a 2px `ink-2` line and the "By hand" proof.
- **Waiting:** the plum dashed stub on plum wash.
- **Planned:** dots.
- **Unchecked:** nothing. The break is the message.

It is drawn, not imaged: a dash pattern or repeating gradient (Compose `drawBehind`, SwiftUI `Canvas`).

**The weave** is the one authored motion. Confirming a waiting row runs the thread in over 560ms in 7 steps (`steps(7)`, windows appearing one by one), lifts the plum wash over 700ms on `cubic-bezier(.16,1,.3,1)`, then prints the "Checked" proof word over 400ms (blur and tracking settling to rest). Under reduced motion the row goes straight to its settled, threaded state. Everything else moves with the platform's own transitions; the reference's state changes use 120ms and 250ms.

### Budgets

A 12px track on `sunk` capped at 80% of the row width, so overspend up to 125% still fits. Ink hatching fills to what's spent; an engraved seal pin marks the cap; past it, vermilion cross-hatch. A 2px plum tick marks even pace for today. The left-over leads in Bodoni; when over, the figure, pin and foot turn vermilion and the foot gives the percentage. A key line explains the pin and the tick.

### Outlook

The engraved walk: one scale above and below zero, with zero always leaving at least a 16%-of-max band below it so going under is visible. Above zero the area is note-green hatching under an ink line; below, vermilion cross-hatch under a vermilion line. Zero is a double rule, labelled. The lowest point gets a small seal and its date. What-ifs are switches, not a free slider; each recomputes the projection and the sentence above it.

## Do's and Don'ts

### Do:

- **Do** run the gold thread only down rows a person has checked: 5px, 9 on, 6 off, 1.5px highlight.
- **Do** set every big figure in Bodoni Moda at `opsz` 11, with the minus in the interface face.
- **Do** keep row amounts, labels and all words in Hanken Grotesk on Android and SF Pro on iPhone.
- **Do** pair every money-in figure with a `+` so income reads in monochrome.
- **Do** give quieter states their own measured colour (`ink-future` 6.16:1, `ink-3` 5.75:1).
- **Do** use `rule-strong` (3.2:1) for any stroke that defines a control.
- **Do** spend note green on one primary action per view.
- **Do** generate guilloche, seals and pins from the hypotrochoid; port the function, never ship SVG.
- **Do** keep the weave behind the reduced-motion setting and show the settled thread instead.
- **Do** design the dark scheme as deep green paper and test it on its own.
- **Do** keep 48px targets on Android and 44pt on iPhone, 8px apart, and nothing stateful under 11px.

### Don't:

- **Don't** use plum, gold or vermilion for anything but their one job.
- **Don't** set any word in gold or gold-hi; use `gold-text`.
- **Don't** colour spending vermilion; money out is ink in the ledger and slate in charts.
- **Don't** fade a row or label with opacity to make it quieter.
- **Don't** use Bodoni's high-contrast optical sizes or its minus sign.
- **Don't** put Liquid Glass on rows, stubs, the note field or charts.
- **Don't** let the world supply navigation, sheets, back behaviour or control shapes; those are native.
- **Don't** port the `.mt-*` classes as a component library.
- **Don't** add a second authored animation beside the weave.
- **Don't** use a gradient hero balance, an account-card carousel or a category donut as the opening view.
- **Don't** present sample figures, merchants or dates as real users or usage.
