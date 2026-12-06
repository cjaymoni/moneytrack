import MoneytrackKit
import SwiftUI

/// Category choice as engraved seal buttons, four to a row. Pressing the chosen one again
/// files it nowhere, which is a real answer rather than an error. With `onMore`, the grid
/// shows three seals and a fourth that opens every category.
struct SealGrid: View {
    let categories: [CategoryDto]
    let chosenId: String?
    var onMore: (() -> Void)?
    let onChoose: (String?) -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let byId = Dictionary(model.categories.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 4), spacing: 8) {
            ForEach(shown, id: \.id) { category in
                let isChosen = category.id == chosenId
                Button {
                    onChoose(isChosen ? nil : category.id)
                } label: {
                    tile(letter: sealInitial(category.name), name: category.name, isChosen: isChosen)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(fullName(category, byId))
                .accessibilityValue(isChosen ? "Chosen. Press again for no category" : "")
                .accessibilityAddTraits(isChosen ? .isSelected : [])
            }
            if let onMore {
                Button(action: onMore) { tile(letter: "+", name: "More", isChosen: false) }
                    .buttonStyle(.plain)
                    .accessibilityLabel("More categories")
            }
        }
    }

    /// Three seals and More: the chosen one first, so a guess is always in view.
    private var shown: [CategoryDto] {
        guard onMore != nil else { return categories }
        let chosen = categories.filter { $0.id == chosenId }
        return Array((chosen + categories.filter { $0.id != chosenId }).prefix(3))
    }

    // Primary, not note: note green vanishes on the dark scheme's paper.
    private var accent: Color { scheme == .dark ? Palette.income : Palette.note }

    private func tile(letter: String, name: String, isChosen: Bool) -> some View {
        VStack(spacing: 6) {
            Seal(size: 34, color: isChosen ? accent : Palette.ink3, letter: letter)
            Text(name)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(Palette.ink)
                .multilineTextAlignment(.center)
                .lineLimit(2)
                .minimumScaleFactor(0.85)
        }
        .frame(maxWidth: .infinity, minHeight: 74)
        .padding(.vertical, 8)
        .padding(.horizontal, 4)
        .background(isChosen ? accent.opacity(0.10) : Color.clear, in: RoundedRectangle(cornerRadius: 22))
        .background(Palette.surface.opacity(0.8), in: RoundedRectangle(cornerRadius: 22))
        .overlay(RoundedRectangle(cornerRadius: 22).strokeBorder(isChosen ? accent : Palette.rule, lineWidth: isChosen ? 1.5 : 1))
    }
}

/// Every category of one kind, to pick from when the three seals on show are not enough.
struct AllCategoriesSheet: View {
    let kind: CategoryKind
    let chosenId: String?
    let onChoose: (String?) -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            SheetBar(title: "Category", trailing: SheetButton(kind: .close, label: "Close") { dismiss() })
            ScrollView {
                SealGrid(categories: ordered(model.categories, kind: kind), chosenId: chosenId) { id in
                    onChoose(id)
                    dismiss()
                }
                .padding(20)
            }
        }
        .presentationDetents([.medium, .large])
        .paperSheetBackground()
    }
}

/// An alert printed as a note being checked: the engraved card and its facts, any ledger row
/// it may already be with a way to say so, seals to fix the guess, then Not mine or Add.
struct CheckSheet: View {
    let line: InboxLineDto
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var categoryId: String?
    @State private var isPickingMore = false

    var body: some View {
        let candidate = line.candidate
        VStack(alignment: .leading, spacing: 0) {
            SheetBar(title: "Check alert", trailing: SheetButton(kind: .close, label: "Close") { dismiss() })
            note(candidate)
                .padding(.horizontal, 16)
                .padding(.top, 4)
            ScrollView {
            VStack(alignment: .leading, spacing: 0) {
            if !line.suspects.isEmpty || !line.twins.isEmpty {
                duplicates.padding(.horizontal, 20).padding(.top, 14)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text("Category").font(.system(size: 15, weight: .bold)).foregroundStyle(Palette.ink)
                Text(candidate.categoryId == nil ? "Choose where it goes." : "Guessed from what you've filed before.")
                    .font(.system(size: 13))
                    .foregroundStyle(Palette.ink3)
                SealGrid(categories: ordered(model.categories, kind: kindFor(candidate.direction)), chosenId: categoryId,
                         onMore: { isPickingMore = true }) { categoryId = $0 }
                    .padding(.top, 10)
            }
            .padding(.horizontal, 20)
            .padding(.top, 14)
            Grid(horizontalSpacing: 10) {
                GridRow {
                    SheetPill(title: "Not mine") {
                        model.reject(line)
                        dismiss()
                    }
                    .gridCellColumns(2)
                    SheetPill(title: addLineTitle(line), systemImage: "checkmark", isProminent: true) {
                        model.accept(line, categoryId: categoryId)
                        dismiss()
                    }
                    .gridCellColumns(3)
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 16)
            .padding(.bottom, 20)
            }
            }
        }
        .onAppear { categoryId = candidate.categoryId }
        .sheet(isPresented: $isPickingMore) {
            AllCategoriesSheet(kind: kindFor(candidate.direction), chosenId: categoryId) { categoryId = $0 }
        }
    }

    private func note(_ candidate: CandidateDto) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(candidate.counterparty ?? candidate.label)
                .font(.system(size: 15, weight: .bold))
                .foregroundStyle(Palette.onNote2)
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text(currencyMark(candidate.amount.currency))
                    .font(.system(size: 18, weight: .bold))
                    .tracking(0.7)
                    .foregroundStyle(Palette.onNote2)
                figure(signedText(candidate.amount, candidate.direction).replacingOccurrences(of: "+", with: ""), size: 46, relativeTo: .largeTitle)
                    .foregroundStyle(Palette.onNote)
                    .minimumScaleFactor(0.6)
                    .lineLimit(1)
            }
            .padding(.top, 4)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(candidate.direction == .in ? "In" : "Out") \(balanceText(candidate.amount)) \(candidate.amount.currency)")
            HStack(alignment: .firstTextBaseline, spacing: 16) {
                fact("From", model.accountName(candidate.accountId) ?? line.fileName ?? "Unknown")
                fact("When", when(candidate))
            }
            .padding(.top, 12)
        }
        .padding(EdgeInsets(top: 14, leading: 32, bottom: 18, trailing: 16))
        .frame(maxWidth: .infinity, alignment: .leading)
        .background { CheckNoteBackground() }
        .clipShape(RoundedRectangle(cornerRadius: 30))
        .overlay(alignment: .leading) {
            Dashes(x: 15, on: 3, off: 4)
                .fill(Palette.onNote2.opacity(0.7))
                .frame(width: 30)
                .padding(.vertical, 16)
                .accessibilityHidden(true)
        }
    }

    /// Ledger rows this line may already be, each with "It's the same one", and other waiting
    /// lines that read the same.
    private var duplicates: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(line.suspects, id: \.transaction.id) { suspect in
                let row = suspect.transaction
                VStack(alignment: .leading, spacing: 6) {
                    Text(suspectHeading(suspect)).font(.system(size: 13, weight: .semibold)).foregroundStyle(Palette.vermilion)
                    HStack(alignment: .firstTextBaseline) {
                        VStack(alignment: .leading, spacing: 1) {
                            Text(row.label).font(.system(size: 15, weight: .semibold)).foregroundStyle(Palette.ink)
                            Text([model.words.short(instant(row.bookedAt)), model.accountName(row.accountId)].compactMap { $0 }.joined(separator: " · "))
                                .font(.system(size: 13)).foregroundStyle(Palette.ink3)
                        }
                        Spacer(minLength: 8)
                        Text(signedText(row.amount, row.direction)).font(.system(size: 15, weight: .semibold).monospacedDigit())
                            .foregroundStyle(row.direction == .in ? Palette.income : Palette.ink)
                    }
                    .accessibilityElement(children: .combine)
                    Button("It's the same one") {
                        model.merge(line, into: row.id)
                        dismiss()
                    }
                    .font(.system(size: 15, weight: .semibold))
                    .tint(Palette.action)
                    .accessibilityHint("Marks this line as already in the ledger. Nothing new is added.")
                }
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(SheetFill.quiet, in: RoundedRectangle(cornerRadius: 18))
            }
            ForEach(twinLines(line), id: \.self) { warning in
                Text(warning).font(.system(size: 13)).foregroundStyle(Palette.vermilion)
            }
            if !line.twins.isEmpty {
                Text("Adding both would count it twice. Remove the copy you don't want.")
                    .font(.system(size: 13)).foregroundStyle(Palette.ink3)
            }
        }
    }

    private func fact(_ name: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 16) {
            Text(name).foregroundStyle(Palette.onNote2)
            Text(value).foregroundStyle(Palette.onNote)
        }
        .font(.system(size: 13.5, weight: .semibold))
        .lineLimit(1)
        .accessibilityElement(children: .combine)
    }

    /// `Today, 09:38` for an alert, the day alone for a statement line, which has no time.
    private func when(_ candidate: CandidateDto) -> String {
        let at = instant(candidate.bookedAt)
        if line.source == .csv || line.source == .ofx { return model.words.short(at) }
        let day = Calendar.current.isDateInToday(at) ? "Today" : model.words.short(at)
        return "\(day), \(model.words.time(at))"
    }
}

/// The checked note's engraving: note green under a plum glow, with the rosette.
private struct CheckNoteBackground: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        ZStack(alignment: .topTrailing) {
            LinearGradient(colors: [Palette.note2, Palette.note], startPoint: UnitPoint(x: 0.2, y: 0), endPoint: UnitPoint(x: 0.8, y: 1))
            // The dark scheme's plum is light; mixed in at the same strength it greys the note.
            RadialGradient(colors: [Palette.plum.opacity(scheme == .dark ? 0.22 : 0.6), .clear], center: .topTrailing, startRadius: 0, endRadius: 260)
            Rosette()
                .frame(width: 240, height: 240)
                .offset(x: 80, y: -50)
        }
        .accessibilityHidden(true)
    }
}

/// A new entry: the amount is the figure itself, then direction and a category. Under five
/// seconds: amount, seal, save. Below the seals, details for when they matter: what it was,
/// who with, the day, and whether it has happened yet.
///
/// Given a row, the same sheet changes it: filled in, its account fixed, with no Move (a row
/// does not become a move by editing) and a Delete at the foot.
struct EntrySheet: View {
    /// The segmented control's three choices: a row in or out of one account, or a move
    /// between two of the person's own.
    enum Kind: Hashable {
        case out
        case `in`
        case move

        var direction: Direction { self == .in ? .in : .out }
    }

    /// The row being changed, or nil for a new entry. State, not a constant: when the row
    /// changes while the sheet is open, the sheet takes it as it now stands.
    @State private var editing: TransactionDto?
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var amount = ""
    @State private var kind: Kind = .out
    @State private var toAccountId: String?
    @State private var categoryId: String?
    /// The person pressed a seal, so `categoryId` is theirs; until then a suggestion may fill it.
    @State private var isCategoryByHand = false
    @State private var suggested: CategorySuggestion?
    @State private var details = EntryDetails()
    @State private var accountId: String?
    @State private var problem: String?
    @State private var isSaving = false
    @State private var isPickingMore = false
    @State private var isConfirmingDelete = false
    @FocusState private var amountFocused: Bool
    /// How long typing must pause before the words are read for a category.
    private static let suggestionPause: Duration = .milliseconds(350)

    /// Filled from `editing` here rather than on appear, so the direction's change handler,
    /// which clears the category, does not fire for the row's own direction.
    init(editing: TransactionDto? = nil) {
        _editing = State(initialValue: editing)
        guard let editing else { return }
        let draft = entryDraft(from: editing)
        _amount = State(initialValue: draft.amount)
        _kind = State(initialValue: draft.direction == .in ? .in : .out)
        _categoryId = State(initialValue: draft.categoryId)
        // A row already filed keeps its category; an unfiled one may still take a suggestion.
        _isCategoryByHand = State(initialValue: draft.categoryId != nil)
        _details = State(initialValue: draft.details)
        _accountId = State(initialValue: editing.accountId)
    }

    private var account: AccountDto? {
        if let editing { return model.accounts.first { $0.id == editing.accountId } }
        return model.accounts.first { $0.id == accountId } ?? model.defaultAccount
    }
    private var direction: Direction { kind.direction }
    /// Accounts a move can go to: the others in the same currency, since a move never converts.
    private var moveTargets: [AccountDto] {
        model.accounts.filter { $0.id != account?.id && $0.currency == account?.currency && $0.archivedAt == nil }
    }
    private var toAccount: AccountDto? { moveTargets.first { $0.id == toAccountId } ?? moveTargets.first }
    private var canSave: Bool { !amount.isEmpty && !isSaving && (kind != .move || toAccount != nil) }

    var body: some View {
        VStack(spacing: 0) {
            SheetBar(
                title: editing == nil ? "New entry" : "Change entry",
                leading: SheetButton(kind: .close, label: "Cancel") { dismiss() },
                trailing: SheetButton(kind: .save, label: saveLabel, isEnabled: canSave, action: save)
            )
            accountPicker.padding(.top, 2)
            amountField.padding(.top, 10)
            if let problem {
                Text(problem)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(Palette.vermilion)
                    .padding(.horizontal, 20)
            }
            Picker("Direction", selection: $kind) {
                Text("Money out").tag(Kind.out)
                Text("Money in").tag(Kind.in)
                if editing == nil { Text("Move").tag(Kind.move) }
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 20)
            .padding(.top, 14)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if kind == .move {
                        moveTarget
                    } else {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(hint).font(.system(size: 13)).foregroundStyle(Palette.ink3)
                            SealGrid(categories: ordered(model.categories, kind: kindFor(direction)), chosenId: categoryId,
                                     onMore: { isPickingMore = true }) { file(under: $0) }
                        }
                    }
                    detailRows.padding(.top, 16)
                    if editing != nil { deleteButton.padding(.top, 20) }
                }
                .padding(.horizontal, 20)
                .padding(.top, 12)
                .padding(.bottom, 24)
            }
            .scrollDismissesKeyboard(.interactively)
        }
        .onChange(of: kind) {
            categoryId = nil
            isCategoryByHand = false
            suggested = nil
            problem = nil
        }
        // Asked again when the words or the direction change: money in is filed under income.
        .task(id: kind == .move ? nil : SuggestionAsked(query: details.suggestionQuery, direction: direction)) { await suggest() }
        .onAppear {
            // A change is usually to the words or the day, not the figure: no keyboard over them.
            if editing == nil { amountFocused = true }
            #if DEBUG
            // Debug launch flag `-entryKind move`: open on Move, for screenshots.
            if UserDefaults.standard.string(forKey: "entryKind") == "move" { kind = .move }
            #endif
        }
        .sheet(isPresented: $isPickingMore) {
            AllCategoriesSheet(kind: kindFor(direction), chosenId: categoryId) { file(under: $0) }
        }
        .confirmationDialog(
            editing.map { deleteQuestion(label: $0.label, amount: signedText($0.amount, $0.direction)) } ?? "",
            isPresented: $isConfirmingDelete,
            titleVisibility: .visible
        ) {
            Button("Delete entry", role: .destructive, action: delete)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(deleteConsequence(isPlanned: editing?.status == .pending))
        }
    }

    private var deleteButton: some View {
        Button(role: .destructive) { isConfirmingDelete = true } label: {
            Text("Delete entry")
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Palette.vermilion)
                .frame(maxWidth: .infinity, minHeight: 46)
                .background(SheetFill.quiet, in: RoundedRectangle(cornerRadius: 18))
        }
        .buttonStyle(.plain)
        .disabled(isSaving)
    }

    private func delete() {
        guard let editing, let ledger = model.ledger else { return }
        isSaving = true
        problem = nil
        Task {
            do {
                try await ledger.deleteTransaction(editing.id)
                dismiss()
            } catch {
                problem = entryRefusal(error, "That entry was not deleted. Try again.")
                isSaving = false
            }
        }
    }

    /// What it was, who with, the day, and whether it has happened: each defaults to what the
    /// fast path needs, so none has to be touched.
    private var detailRows: some View {
        VStack(spacing: 0) {
            detailRow("What it was") {
                TextField(labelPrompt, text: $details.label)
                    .multilineTextAlignment(.trailing)
                    .submitLabel(.done)
            }
            if kind != .move {
                Divider().overlay(Palette.rule)
                detailRow("Who with") {
                    TextField("Optional", text: $details.counterparty)
                        .multilineTextAlignment(.trailing)
                        .textContentType(.name)
                        .submitLabel(.done)
                }
            }
            Divider().overlay(Palette.rule)
            detailRow("Day") {
                DatePicker("Day", selection: dayBinding, displayedComponents: .date)
                    .labelsHidden()
                    .tint(Palette.action)
            }
            Divider().overlay(Palette.rule)
            Toggle(isOn: $details.isExpected) {
                VStack(alignment: .leading, spacing: 1) {
                    Text("Still to happen").foregroundStyle(Palette.ink)
                    Text("Counted in the outlook, not the balance.").font(.system(size: 12)).foregroundStyle(Palette.ink3)
                }
            }
            .tint(Palette.action)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
        }
        .font(.system(size: 15))
        .background(SheetFill.quiet, in: RoundedRectangle(cornerRadius: 18))
    }

    private func detailRow<Field: View>(_ title: String, @ViewBuilder field: () -> Field) -> some View {
        HStack(spacing: 12) {
            Text(title).foregroundStyle(Palette.ink)
            Spacer(minLength: 8)
            field().foregroundStyle(Palette.ink)
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 46)
    }

    private var labelPrompt: String {
        if kind == .move { return "To \(toAccount?.name ?? "another account")" }
        return model.categoryName(categoryId) ?? "Like Trotro"
    }

    /// The day shown is today until one is picked; picking one ahead switches on still to happen.
    private var dayBinding: Binding<Date> {
        Binding(
            get: { details.day ?? Date() },
            set: { details = details.dated($0, today: Date(), calendar: model.words.calendar) }
        )
    }

    private func file(under id: String?) {
        categoryId = id
        isCategoryByHand = true
    }

    /// Reads the words typed for a category once typing pauses. Only fills the seal while the
    /// person has not pressed one; after that the suggestion is only shown.
    private func suggest() async {
        guard let query = details.suggestionQuery, let ledger = model.ledger else {
            suggested = nil
            if !isCategoryByHand { categoryId = nil }
            return
        }
        do {
            try await Task.sleep(for: Self.suggestionPause)
            let verdict = try await ledger.suggestCategory(label: query.label, counterparty: query.counterparty, direction: direction)
            let found = suggestion(from: verdict, categories: model.categories)
            suggested = found
            if !isCategoryByHand { categoryId = found?.categoryId }
        } catch is CancellationError {
            return
        } catch {
            // A suggestion is a convenience: without one the person picks a seal as before.
            suggested = nil
        }
    }

    @ViewBuilder
    private var accountPicker: some View {
        if editing != nil {
            // An entry stays in its account; moving money between accounts is a move.
            Text("\(kind == .in ? "In" : "From") \(account?.name ?? "")")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Palette.ink)
                .padding(.horizontal, 14)
                .frame(height: 34)
                .background(SheetFill.quiet, in: Capsule())
        } else {
            accountMenu
        }
    }

    private var accountMenu: some View {
        Menu {
            Picker("Account", selection: Binding(get: { account?.id ?? "" }, set: { accountId = $0 })) {
                ForEach(model.accounts, id: \.id) { Text($0.name).tag($0.id) }
            }
        } label: {
            HStack(spacing: 4) {
                Text("\(kind == .in ? "To" : "From") \(account?.name ?? "")").font(.system(size: 14, weight: .semibold))
                Image(systemName: "chevron.down").font(.system(size: 11, weight: .bold))
            }
            .foregroundStyle(Palette.ink)
            .padding(.leading, 14)
            .padding(.trailing, 12)
            .frame(height: 34)
            .background(SheetFill.quiet, in: Capsule())
        }
        .accessibilityLabel("Account: \(account?.name ?? "none"). Change")
    }

    /// Where a move goes. Only accounts in the same currency are offered; with none, says why.
    @ViewBuilder
    private var moveTarget: some View {
        if let toAccount {
            VStack(alignment: .leading, spacing: 8) {
                Text("Between your own accounts. It is not counted as spending.")
                    .font(.system(size: 13))
                    .foregroundStyle(Palette.ink3)
                Menu {
                    Picker("To account", selection: Binding(get: { toAccount.id }, set: { toAccountId = $0 })) {
                        ForEach(moveTargets, id: \.id) { Text($0.name).tag($0.id) }
                    }
                } label: {
                    HStack(spacing: 4) {
                        Text("To \(toAccount.name)").font(.system(size: 14, weight: .semibold))
                        Image(systemName: "chevron.down").font(.system(size: 11, weight: .bold))
                    }
                    .foregroundStyle(Palette.ink)
                    .padding(.leading, 14)
                    .padding(.trailing, 12)
                    .frame(height: 34)
                    .background(SheetFill.quiet, in: Capsule())
                }
                .accessibilityLabel("To account: \(toAccount.name). Change")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            Text("A move needs a second account in \(account?.currency ?? "the same currency"). Open one from You.")
                .font(.system(size: 13))
                .foregroundStyle(Palette.ink3)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var amountField: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(currencyMark(account?.currency ?? "GHS"))
                .font(.system(size: 18, weight: .bold))
                .tracking(0.7)
                .foregroundStyle(Palette.ink3)
            TextField("0", text: $amount)
                .font(Figures.font(size: 72, relativeTo: .largeTitle))
                .foregroundStyle(Palette.ink)
                .tint(Palette.gold)
                .keyboardType(.decimalPad)
                .focused($amountFocused)
                .fixedSize()
                .accessibilityLabel("Amount in \(account?.currency ?? "")")
        }
        .frame(maxWidth: .infinity, minHeight: 76)
    }

    private var hint: String {
        if let suggested, suggested.categoryId == categoryId, !isCategoryByHand { return "Suggested: \(suggested.reason)" }
        if let name = model.categoryName(categoryId) { return "Filed under \(name)" }
        return direction == .in ? "Where did it come from?" : "What was it for?"
    }

    private var saveLabel: String {
        if editing != nil { return "Save changes" }
        guard !amount.isEmpty else { return "Save" }
        let figure = "\(currencyMark(account?.currency ?? ""))\(amount)"
        switch kind {
        case .move: return "Move \(figure) to \(toAccount?.name ?? "another account")"
        case .in: return "Save \(figure) in"
        case .out: return "Save \(figure) out"
        }
    }

    private func save() {
        if let editing {
            saveChange(to: editing)
            return
        }
        guard let account, let ledger = model.ledger else { return }
        let fallback = kind == .move
            ? toAccount.map { "To \($0.name)" }
            : model.categoryName(categoryId) ?? (direction == .in ? "Money in" : "Money out")
        let entry: CheckedEntry
        switch checkEntry(amount: amount, currency: account.currency, details: details, fallbackLabel: fallback,
                          isMove: kind == .move, now: Date(), calendar: model.words.calendar) {
        case .refused(let why):
            problem = why
            return
        case .ready(let checked):
            entry = checked
        }
        isSaving = true
        problem = nil
        Task {
            do {
                if kind == .move {
                    guard let toAccount else { isSaving = false; return }
                    _ = try await ledger.recordTransfer(from: account.id, to: toAccount.id, minorUnits: entry.minorUnits,
                                                    currency: account.currency, label: entry.label,
                                                    bookedAt: entry.bookedAt, status: entry.status)
                } else {
                    _ = try await ledger.record(accountId: account.id, direction: direction, minorUnits: entry.minorUnits,
                                                currency: account.currency, label: entry.label, bookedAt: entry.bookedAt,
                                                status: entry.status, counterparty: entry.counterparty, categoryId: categoryId)
                }
                dismiss()
            } catch {
                problem = refusalOr(error, kind == .move ? "That move was not saved. Try again." : "That entry was not saved. Try again.")
                isSaving = false
            }
        }
    }

    /// Writes what the sheet holds over `row`, as `editRequest` checks it.
    private func saveChange(to row: TransactionDto) {
        guard let ledger = model.ledger else { return }
        // The row's account went while the sheet was open: say so rather than doing nothing.
        guard account != nil else {
            problem = entryGone
            return
        }
        let fallback = model.categoryName(categoryId) ?? (direction == .in ? "Money in" : "Money out")
        let request: EditRequest
        switch editRequest(row: row, amount: amount, direction: direction, categoryId: categoryId, details: details,
                           fallbackLabel: fallback, now: Date(), calendar: model.words.calendar) {
        case .refused(let why):
            problem = why
            return
        case .ready(let checked):
            request = checked
        }
        isSaving = true
        problem = nil
        Task {
            switch await ledger.save(request, fallback: "Your changes were not saved. Try again.") {
            case .saved:
                dismiss()
            case .changed(let current):
                // What was typed stays; the next save is made over the row as it now stands.
                editing = current
                problem = entryChanged
                isSaving = false
            case .refused(let why):
                problem = why
                isSaving = false
            }
        }
    }
}

/// What a category suggestion was asked about: the words and which way the money went.
private struct SuggestionAsked: Hashable {
    let query: SuggestionQuery?
    let direction: Direction
}

/// No account yet: the one thing to do is open one.
struct FirstAccount: View {
    @State private var isOpening = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Start with one account.").font(.title2.bold()).foregroundStyle(Palette.ink)
            Text("The wallet in your pocket, a MoMo number or a bank account. Each keeps its own balance and its own currency. Everything stays on this phone.")
                .font(.body)
                .foregroundStyle(Palette.ink2)
            Button("Open an account") { isOpening = true }
                .buttonStyle(.borderedProminent)
                .buttonBorderShape(.capsule)
                .controlSize(.large)
                .tint(Palette.action)
                .foregroundStyle(Palette.onAction)
        }
        .padding(20)
        .sheet(isPresented: $isOpening) { NewAccountSheet() }
    }
}

/// Opens an account: a name, a kind, and what it holds today.
struct NewAccountSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var kind: AccountKind = .momo
    @State private var opening = ""
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            Form {
                TextField("Name", text: $name)
                Picker("Kind", selection: $kind) {
                    ForEach([AccountKind.cash, .momo, .bank, .card], id: \.self) { Text(kindName($0)).tag($0) }
                }
                TextField("What it holds today, GHS", text: $opening).keyboardType(.decimalPad)
                if let problem { Text(problem).foregroundStyle(Palette.vermilion) }
            }
            .navigationTitle("New account")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Open", action: open)
                        .buttonStyle(.borderedProminent)
                        .tint(Palette.action)
                        .foregroundStyle(Palette.onAction)
                        .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
    }

    private func open() {
        guard let ledger = model.ledger else { return }
        let minor: Int64
        do {
            minor = opening.isEmpty ? 0 : try Ledger.parse(amount: opening, currency: "GHS").minorUnits
        } catch {
            problem = "Enter the amount as digits, like 12.50 — no commas."
            return
        }
        Task {
            do {
                let account = try await ledger.openAccount(name: name.trimmingCharacters(in: .whitespaces), kind: kind, currency: "GHS", openingMinorUnits: minor)
                model.scope = .account(account.id)
                dismiss()
            } catch {
                problem = "The account was not opened. Try again."
            }
        }
    }
}
