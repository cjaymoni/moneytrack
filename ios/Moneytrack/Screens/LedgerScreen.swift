import MoneytrackKit
import SwiftUI

/// The ledger, as `design/mobile/iphone` draws it: the engraved field with the balance and
/// each account's share, the alerts waiting for a check, then every day newest first, a
/// ruled TODAY line, and what is planned.
struct LedgerScreen: View {
    @Environment(AppModel.self) private var model
    /// The row open in the entry sheet, to change or delete.
    @State private var editing: EditedRow?
    /// The row whose delete is being confirmed, from the long-press menu.
    @State private var deleting: TransactionDto?
    /// The balance correction whose undo is being offered.
    @State private var correcting: BoardRow?
    /// The move whose actions are open: mark it as made, or delete both sides.
    @State private var movingRow: BoardRow?
    @State private var isOpeningAccount = false
    @State private var isImporting = false
    @State private var isCounting = false
    @State private var isFieldGone = false

    var body: some View {
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    field
                    if model.accounts.isEmpty {
                        FirstAccount()
                    } else if let board = model.board {
                        if !model.waiting.isEmpty { waitingGroup }
                        if board.isEmpty {
                            Text("Nothing recorded yet. What you add shows here, newest first.")
                                .font(.body)
                                .foregroundStyle(Palette.ink2)
                                .padding(20)
                        } else {
                            days(board)
                        }
                    }
                }
                .padding(.bottom, 140)
            }
            .onScrollFieldGone($isFieldGone)
            .background(Palette.paper)
            .toolbar { toolbarContent }
            .toolbarColorScheme(isFieldGone ? nil : .dark, for: .navigationBar)
            .toolbarBackground(.hidden, for: .navigationBar)
            .navigationBarTitleDisplayMode(.inline)
            .sheet(item: $editing) { edited in
                EntrySheet(editing: edited.row)
            }
            .confirmationDialog(
                deleting.map { deleteQuestion(label: $0.label, amount: signedText($0.amount, $0.direction)) } ?? "",
                isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                titleVisibility: .visible,
                presenting: deleting
            ) { row in
                Button("Delete entry", role: .destructive) { model.deleteRow(row.id) }
                Button("Cancel", role: .cancel) {}
            } message: { row in
                Text(deleteConsequence(isPlanned: row.status == .pending))
            }
            .confirmationDialog(
                correcting.map { "\($0.label), \($0.amount)" } ?? "",
                isPresented: Binding(get: { correcting != nil }, set: { if !$0 { correcting = nil } }),
                titleVisibility: .visible,
                presenting: correcting
            ) { row in
                Button("Undo correction", role: .destructive) { model.undoCorrection(row.id) }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text("A correction makes the balance match what you counted. Undo it, then count again if the figure was wrong.")
            }
            .sheet(isPresented: $isOpeningAccount) { NewAccountSheet() }
            .sheet(isPresented: $isImporting) { ImportSheet() }
            .sheet(isPresented: $isCounting) { CountSheet() }
            .opensAtLaunch("count", $isCounting)
            #if DEBUG
            // Debug launch flag `-openForm edit`: the newest ordinary row opens in the entry
            // sheet once the board has loaded, for screenshots.
            .task(id: model.revision) {
                guard UserDefaults.standard.string(forKey: "openForm") == "edit", editing == nil,
                      let row = model.board?.days.flatMap(\.rows).compactMap({ model.rowsById[$0.id] })
                        .first(where: { opening(for: $0) == .edit && $0.categoryId != nil }) else { return }
                UserDefaults.standard.removeObject(forKey: "openForm")
                editing = EditedRow(row: row)
            }
            #endif
            .confirmationDialog(
                movingRow.map { "\($0.label), \($0.amount)" } ?? "",
                isPresented: Binding(get: { movingRow != nil }, set: { if !$0 { movingRow = nil } }),
                titleVisibility: .visible,
                presenting: movingRow
            ) { row in
                if row.isPlanned {
                    Button("Mark as moved") { model.markHappened(row) }
                }
                if let transferId = row.transferId {
                    Button("Delete move", role: .destructive) { model.deleteMove(transferId) }
                }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text("A move changes both accounts. Deleting it takes it out of both.")
            }
        }
    }

    // MARK: Toolbar

    @ToolbarContentBuilder
    private var toolbarContent: some ToolbarContent {
        ToolbarItem(placement: .principal) {
            // Once the field scrolls away, the title moves inline with the balance under it.
            if isFieldGone, let header = model.board?.header {
                VStack(spacing: 0) {
                    Text("Ledger").font(.headline)
                    Text(currencyMark(header.currency) + header.balance)
                        .font(.caption.weight(.medium))
                        .foregroundStyle(Palette.ink3)
                }
                .accessibilityElement(children: .combine)
            }
        }
        ToolbarItem(placement: .topBarTrailing) { scopeMenu }
        if #available(iOS 26.0, *) {
            ToolbarSpacer(.fixed, placement: .topBarTrailing)
        }
        ToolbarItem(placement: .topBarTrailing) { moreMenu }
    }

    private var scopeMenu: some View {
        Menu {
            Picker("Show", selection: Binding(get: { model.scope }, set: { model.scope = $0 })) {
                Text("All accounts").tag(LedgerScope.all)
                ForEach(model.accounts, id: \.id) { account in
                    Text(account.name).tag(LedgerScope.account(account.id))
                }
            }
        } label: {
            HStack(spacing: 4) {
                Text(model.account?.name ?? "All accounts").font(.system(size: 15, weight: .semibold))
                Image(systemName: "chevron.down").font(.system(size: 13, weight: .bold))
            }
            .foregroundStyle(barInk)
        }
        .accessibilityLabel("Showing \(model.account?.name ?? "all accounts"). Change")
    }

    /// Labels on the glass toolbar: light over the green field, ink once it has scrolled away.
    private var barInk: Color { isFieldGone ? Palette.ink : Palette.onNote }

    private var moreMenu: some View {
        Menu {
            Button("Open an account", systemImage: "plus.circle") { isOpeningAccount = true }
            Button("Import a statement", systemImage: "square.and.arrow.down") { isImporting = true }
            Button("Correct a balance", systemImage: "equal.circle") { isCounting = true }
        } label: {
            Image(systemName: "ellipsis").font(.system(size: 17, weight: .bold)).foregroundStyle(barInk)
        }
        .accessibilityLabel("More")
    }

    // MARK: The field

    private var field: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Ledger")
                .font(.system(size: 34, weight: .bold))
                .tracking(-0.34)
                .foregroundStyle(Palette.onNote)
                .accessibilityAddTraits(.isHeader)
            if let header = model.board?.header {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(currencyMark(header.currency))
                        .font(.system(size: 18, weight: .bold))
                        .tracking(0.7)
                        .foregroundStyle(Palette.onNote2)
                    figure(header.balance, size: 60, relativeTo: .largeTitle)
                        .foregroundStyle(Palette.onNote)
                        .minimumScaleFactor(0.5)
                        .lineLimit(1)
                }
                .padding(.top, 8)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Balance \(header.balance) \(header.currency)")
                Text(header.date)
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(Palette.onNote2)
                    .padding(.top, 10)
                if !header.serial.isEmpty { serial(header.serial) }
            }
            WaveBand()
                .frame(height: 22)
                .padding(.horizontal, -20)
                .padding(.top, 6)
        }
        .padding(.horizontal, 20)
        .padding(.top, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        // The engraving runs up behind the status bar and the glass toolbar, and on past the
        // top so pulling the list down never shows paper above the note.
        .background(alignment: .bottom) {
            EngravedField(overhang: fieldOverhang).padding(.top, -fieldOverhang)
        }
    }

    /// How far the field's engraving reaches above its content: the bar area plus overscroll.
    private let fieldOverhang: CGFloat = 600

    /// Each account's balance under the total, divided by thin rules, like a note's serial.
    private func serial(_ entries: [SerialEntry]) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(alignment: .top, spacing: 0) {
                ForEach(Array(entries.enumerated()), id: \.element.id) { index, entry in
                    VStack(alignment: .leading, spacing: 1) {
                        Text(entry.name).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Palette.onNote2)
                        Text(entry.balance).font(.system(size: 16, weight: .bold)).monospacedDigit().foregroundStyle(Palette.onNote)
                    }
                    .padding(.leading, index == 0 ? 0 : 12)
                    .padding(.trailing, 10)
                    .frame(minWidth: 104, alignment: .leading)
                    .overlay(alignment: .leading) {
                        if index > 0 { Rectangle().fill(Palette.onNote2.opacity(0.45)).frame(width: 1) }
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
        .padding(.top, 12)
        .padding(.horizontal, -20)
        .contentMargins(.horizontal, 20, for: .scrollContent)
    }

    // MARK: Waiting

    private var waitingGroup: some View {
        VStack(alignment: .leading, spacing: 8) {
            GroupHead(title: waitingTitle(model.waiting.count), detail: waitingSource(model.waiting), isWaiting: true)
            ForEach(model.waiting, id: \.id) { line in
                WaitingStub(line: line, onEdit: { model.checking = line })
            }
        }
    }

    // MARK: Days

    @ViewBuilder
    private func days(_ board: Board) -> some View {
        ForEach(board.days) { day in
            GroupHead(title: day.title, detail: day.total)
            ForEach(Array(day.rows.enumerated()), id: \.element.id) { index, row in
                rowView(row, isFirst: index == 0)
            }
        }
        TodayRule(hasPlanned: !board.planned.isEmpty)
        ForEach(Array(board.planned.enumerated()), id: \.element.id) { index, row in
            rowView(row, isFirst: index == 0)
        }
        if board.beyond > 0 {
            Text("\(board.beyond) more planned \(board.beyond == 1 ? "entry" : "entries") after the next \(ledgerAheadDays) days.")
                .font(.subheadline)
                .foregroundStyle(Palette.ink3)
                .padding(.leading, Lane.textX)
                .padding(.trailing, 20)
                .padding(.vertical, 16)
        }
    }

    private func rowView(_ row: BoardRow, isFirst: Bool) -> some View {
        LedgerRowView(row: row, isFirst: isFirst, isWeaving: model.weaving.contains(row.id),
                      onMarkHappened: { model.markHappened(row) })
            .contentShape(Rectangle())
            .onTapGesture { open(row) }
            .accessibilityAction(named: actionName(row)) { open(row) }
            .contextMenu { rowMenu(row) }
    }

    private func actionName(_ row: BoardRow) -> String {
        switch model.rowsById[row.id].map(opening(for:)) {
        case .move: return "Move options"
        case .correction: return "Undo correction"
        case .edit, nil: return "Change or delete"
        }
    }

    /// Long press: the same choices as a tap, plus a direct delete for an ordinary row.
    @ViewBuilder
    private func rowMenu(_ row: BoardRow) -> some View {
        if let stored = model.rowsById[row.id], opening(for: stored) == .edit {
            Button("Change…", systemImage: "pencil") { editing = EditedRow(row: stored) }
            Button("Delete…", systemImage: "trash", role: .destructive) { deleting = stored }
        } else {
            Button(actionName(row)) { open(row) }
        }
    }

    /// A move opens its actions, a correction its undo, and any other row the entry sheet,
    /// filled in, to change or delete.
    private func open(_ row: BoardRow) {
        guard let stored = model.rowsById[row.id] else { return }
        switch opening(for: stored) {
        case .move: movingRow = row
        case .correction: correcting = row
        case .edit: editing = EditedRow(row: stored)
        }
    }
}

/// A group's head: what it is on the left, what it came to on the right.
private struct GroupHead: View {
    let title: String
    let detail: String
    var isWaiting = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(title)
                .font(.system(size: 15, weight: .bold))
                .foregroundStyle(isWaiting ? Palette.plum : Palette.ink)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            Text(detail)
                .font(.system(size: 13, weight: .semibold))
                .monospacedDigit()
                .foregroundStyle(Palette.ink3)
                .multilineTextAlignment(.trailing)
        }
        .padding(.leading, Lane.textX)
        .padding(.trailing, 20)
        .padding(.top, 18)
        .padding(.bottom, 6)
    }
}

/// The double ink rule between what has happened and what is expected, with a seal.
private struct TodayRule: View {
    let hasPlanned: Bool
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 10) {
            Seal(size: 24, color: scheme == .dark ? Palette.income : Palette.note)
            Text("Today").font(.system(size: 13, weight: .heavy)).foregroundStyle(Palette.ink)
            VStack(spacing: 3) {
                Rectangle().fill(Palette.ink).frame(height: 1)
                Rectangle().fill(Palette.ink).frame(height: 1)
            }
            if hasPlanned {
                Text("Planned").font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.ink3)
            }
        }
        .padding(.leading, 14)
        .padding(.trailing, 20)
        .padding(.top, 22)
        .padding(.bottom, 4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(hasPlanned ? "Today. Planned rows follow." : "Today")
        .accessibilityAddTraits(.isHeader)
    }
}

/// One row: what it was, where it sits and how it got here, the amount, its thread in the
/// lane. A row just checked weaves its thread in, then prints its proof word.
struct LedgerRowView: View {
    let row: BoardRow
    let isFirst: Bool
    let isWeaving: Bool
    let onMarkHappened: () -> Void
    @State private var woven: Double = 1
    @State private var printed: Double = 1
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(alignment: .center, spacing: 14) {
            VStack(alignment: .leading, spacing: 2) {
                Text(row.label)
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(row.isPlanned ? Palette.inkFuture : Palette.ink)
                sub
                if row.isDue {
                    Button(row.settleLabel, action: onMarkHappened)
                        .buttonStyle(.bordered)
                        .buttonBorderShape(.capsule)
                        .tint(Palette.ink)
                        .padding(.top, 6)
                }
            }
            Spacer(minLength: 0)
            Text(row.amount)
                .font(.system(size: 17, weight: .bold))
                .monospacedDigit()
                .foregroundStyle(row.isIncome ? Palette.income : (row.isPlanned ? Palette.inkFuture : Palette.ink))
        }
        .padding(.leading, Lane.textX)
        .padding(.trailing, 20)
        .padding(.vertical, 12)
        .frame(minHeight: 66)
        .background(alignment: .leading) { ThreadLane(mark: row.thread, progress: woven) }
        .overlay(alignment: .top) {
            if !isFirst {
                Rectangle().fill(Palette.rule).frame(height: 1).padding(.leading, Lane.textX).padding(.trailing, 20)
            }
        }
        .accessibilityElement(children: .combine)
        .onAppear {
            guard isWeaving, !reduceMotion else { return }
            woven = 0
            printed = 0
            withAnimation(.linear(duration: 0.56)) { woven = 1 }
            withAnimation(.timingCurve(0.16, 1, 0.3, 1, duration: 0.4).delay(0.56)) { printed = 1 }
        }
    }

    /// `MTN MoMo · Groceries · Checked`, the proof word in gold for a stamped row.
    private var sub: Text {
        let base = Text(row.sub).font(.system(size: 13.5)).foregroundColor(Palette.ink3)
        guard let proof = row.proof else { return base }
        let word = Text(proof.rawValue)
            .font(.system(size: 12, weight: proof.isStamp ? .bold : .semibold))
            .tracking(proof.isStamp ? 0.24 + (1 - printed) * 3 : 0)
            .foregroundColor(proof.isStamp ? Palette.goldText : Palette.ink3)
        return base + Text(" · ").font(.system(size: 13.5)).foregroundColor(Palette.ink3) + word
    }
}

/// An alert waiting for a person's check: plum wash, a dashed plum edge, and the confirm line.
private struct WaitingStub: View {
    @Environment(AppModel.self) private var model
    let line: InboxLineDto
    let onEdit: () -> Void

    var body: some View {
        let candidate = line.candidate
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline, spacing: 14) {
                    Text(candidate.counterparty ?? candidate.label)
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(Palette.ink)
                    Spacer(minLength: 0)
                    Text(signedText(candidate.amount, candidate.direction))
                        .font(.system(size: 17, weight: .bold))
                        .monospacedDigit()
                        .foregroundStyle(candidate.direction == .in ? Palette.income : Palette.ink)
                }
                Text(waitingSub(line, accountName: model.accountName(candidate.accountId), now: Date(), words: model.words))
                    .font(.system(size: 13.5))
                    .foregroundStyle(Palette.ink2)
            }
            HStack(spacing: 8) {
                Group {
                    if let name = model.categoryName(candidate.categoryId) {
                        Text("As ") + Text(name).bold().foregroundColor(Palette.ink)
                    } else {
                        Text("No guess yet")
                    }
                }
                .font(.system(size: 13))
                .foregroundStyle(Palette.ink2)
                .frame(maxWidth: .infinity, alignment: .leading)
                Button(action: onEdit) {
                    Text("Edit")
                        .font(.system(size: 15, weight: .bold))
                        .fixedSize()
                        .foregroundStyle(Palette.ink)
                        .padding(.horizontal, 18)
                        .frame(minHeight: 44)
                        .overlay(Capsule().strokeBorder(Palette.plumEdge, lineWidth: 1))
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Change details for \(candidate.label)")
                Button { model.accept(line, categoryId: candidate.categoryId) } label: {
                    Text("Add to ledger")
                        .font(.system(size: 15, weight: .bold))
                        .fixedSize()
                        .foregroundStyle(Palette.onAction)
                        .padding(.horizontal, 18)
                        .frame(minHeight: 44)
                        .background(Palette.action, in: Capsule())
                }
                .buttonStyle(.plain)
            }
        }
        .padding(.leading, 40)
        .padding(.trailing, 12)
        .padding(.vertical, 12)
        .background(alignment: .leading) { ThreadLane(mark: .waiting) }
        .background(Palette.plumWash, in: RoundedRectangle(cornerRadius: 14))
        .padding(.horizontal, 12)
        .contextMenu {
            Button("Add to ledger") { model.accept(line, categoryId: candidate.categoryId) }
            Button("Edit…", action: onEdit)
            Button("Not mine", role: .destructive) { model.reject(line) }
        }
    }
}

extension View {
    /// Sets `isGone` once the list has scrolled the field's balance up under the toolbar, so
    /// the title can move inline. Before iOS 18 the title simply stays in the field.
    @ViewBuilder
    func onScrollFieldGone(_ isGone: Binding<Bool>) -> some View {
        if #available(iOS 18.0, *) {
            onScrollGeometryChange(for: Bool.self) { geometry in
                geometry.contentOffset.y + geometry.contentInsets.top > fieldGoneOffset
            } action: { _, gone in
                isGone.wrappedValue = gone
            }
        } else {
            self
        }
    }
}

/// How far the list scrolls before the field's balance has passed under the toolbar.
private let fieldGoneOffset: CGFloat = 200

/// A row opened in the entry sheet. Identified by the row, so the sheet reopens fresh if the
/// same row is opened again after a change.
struct EditedRow: Identifiable {
    let row: TransactionDto

    var id: String { "\(row.id)@\(row.sync.updatedAt)" }
}
