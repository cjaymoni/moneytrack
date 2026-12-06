import MoneytrackKit
import SwiftUI

/// Repeating payments: each series with how it repeats and when it next falls, starting a new
/// one, and stopping one. Stopping removes the planned rows still to come; rows already in the
/// ledger stay.
struct RecurringScreen: View {
    @Environment(AppModel.self) private var model
    @State private var isAdding = false
    @State private var stopping: RecurringViewDto?

    private var running: [RecurringViewDto] { model.recurring.filter { $0.nextOn != nil } }
    private var ended: [RecurringViewDto] { model.recurring.filter { $0.nextOn == nil } }

    var body: some View {
        List {
            if model.recurring.isEmpty {
                Section {
                    Text("Nothing repeats yet. Add rent, a subscription or your salary, and each date shows in the ledger and the outlook ahead of time.")
                        .foregroundStyle(Palette.ink2)
                }
                .listRowBackground(Palette.surface)
            }
            if !running.isEmpty {
                Section {
                    ForEach(running) { view in
                        SeriesRow(view: view, words: model.words)
                            .swipeActions {
                                Button("Stop", role: .destructive) { stopping = view }
                            }
                            .accessibilityAction(named: "Stop") { stopping = view }
                    }
                }
                .listRowBackground(Palette.surface)
            }
            if !ended.isEmpty {
                Section("Ended") {
                    ForEach(ended) { SeriesRow(view: $0, words: model.words) }
                }
                .listRowBackground(Palette.surface)
            }
        }
        .paperForm()
        .navigationTitle("Repeating")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { isAdding = true } label: { Image(systemName: "plus") }
                    .accessibilityLabel("New repeating payment")
                    .disabled(model.accounts.isEmpty)
            }
        }
        .sheet(isPresented: $isAdding) { SeriesSheet() }
        .opensAtLaunch("series", $isAdding)
        .confirmationDialog(
            stopping.map { "Stop \($0.rule.label)?" } ?? "",
            isPresented: Binding(get: { stopping != nil }, set: { if !$0 { stopping = nil } }),
            titleVisibility: .visible,
            presenting: stopping
        ) { view in
            Button("Stop it", role: .destructive) {
                model.write("The repeating payment was not stopped. Try again.") { _ = try await $0.stopRecurring(view.rule.id) }
            }
        } message: { _ in
            Text("Its planned dates still to come are removed. Anything already in the ledger stays.")
        }
    }
}

/// One series: what it is, how it repeats, its next date and account, and its amount.
private struct SeriesRow: View {
    let view: RecurringViewDto
    let words: DateWords

    var body: some View {
        let rule = view.rule
        let calendar = words.calendar
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(rule.label).font(.body.weight(.semibold)).foregroundStyle(Palette.ink)
                if let starts = calendarDay(rule.startsOn, calendar) {
                    Text(cadence(rule.freq, interval: Int(rule.interval), startsOn: starts, words: words))
                        .font(.subheadline)
                        .foregroundStyle(Palette.ink2)
                }
                Text(nextLine).font(.subheadline).foregroundStyle(Palette.ink3)
            }
            Spacer(minLength: 0)
            Text(signedText(rule.amount, rule.direction))
                .font(.body.weight(.bold).monospacedDigit())
                .foregroundStyle(rule.direction == .in ? Palette.income : Palette.ink)
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }

    private var nextLine: String {
        let next = view.nextOn.flatMap { calendarDay($0, words.calendar) }.map { "Next \(words.short($0))" } ?? "Ended"
        return "\(next) · \(view.accountName)"
    }
}

/// Starts a repeating series: what it is, how much, from which account, and how it repeats.
/// A first date in the past writes the dates already gone as planned rows, to mark as paid.
struct SeriesSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var direction: Direction = .out
    @State private var amount = ""
    @State private var accountId: String?
    @State private var categoryId: String?
    @State private var label = ""
    @State private var interval = 1
    @State private var freq: RecurrenceFreq = .monthly
    @State private var startsOn = Date()
    @State private var hasEnd = false
    @State private var endsOn = Date()
    @State private var problem: String?
    @State private var isSaving = false

    private var account: AccountDto? { model.accounts.first { $0.id == accountId } ?? model.defaultAccount }
    private var categories: [CategoryDto] { ordered(model.categories, kind: kindFor(direction)) }
    private var category: CategoryDto? { categories.first { $0.id == categoryId } }
    private var categoriesById: [String: CategoryDto] {
        Dictionary(model.categories.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Direction", selection: $direction) {
                        Text("Money out").tag(Direction.out)
                        Text("Money in").tag(Direction.in)
                    }
                    .pickerStyle(.segmented)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
                }
                Section {
                    HStack {
                        TextField("Amount", text: $amount)
                            .keyboardType(.decimalPad)
                            .font(.body.monospacedDigit())
                            .accessibilityLabel("Amount in \(account?.currency ?? "")")
                        Text(account?.currency ?? "").foregroundStyle(Palette.ink3)
                    }
                    Picker(direction == .in ? "Into" : "From", selection: Binding(get: { account?.id ?? "" }, set: { accountId = $0 })) {
                        ForEach(model.accounts.filter { $0.archivedAt == nil }, id: \.id) { Text($0.name).tag($0.id) }
                    }
                    Picker("Category", selection: $categoryId) {
                        Text("None").tag(String?.none)
                        ForEach(categories, id: \.id) { Text(fullName($0, categoriesById)).tag(Optional($0.id)) }
                    }
                    TextField(category?.name ?? "What it is, like Rent", text: $label)
                        .textInputAutocapitalization(.sentences)
                        .accessibilityLabel(category == nil ? "What it is" : "What it is, optional")
                }
                .listRowBackground(Palette.surface)
                Section {
                    Picker("Every", selection: $interval) {
                        ForEach(intervalChoices, id: \.self) { Text(String($0)).tag($0) }
                    }
                    Picker("Repeats", selection: $freq) {
                        ForEach([RecurrenceFreq.daily, .weekly, .monthly, .yearly], id: \.self) {
                            Text(freqName($0, interval: interval)).tag($0)
                        }
                    }
                    DatePicker("First date", selection: $startsOn, in: earliestSeriesStart(today: Date(), calendar: model.words.calendar)..., displayedComponents: .date)
                    Toggle("Ends", isOn: $hasEnd).tint(Palette.action)
                    if hasEnd {
                        DatePicker("Last date", selection: $endsOn, in: startsOn..., displayedComponents: .date)
                    }
                } footer: {
                    Text(seriesSummary(freq, interval: interval, startsOn: startsOn, endsOn: hasEnd ? endsOn : nil, today: Date(), words: model.words))
                }
                .listRowBackground(Palette.surface)
                FormProblem(text: problem)
            }
            .paperForm()
            .navigationTitle("New repeating payment")
            .navigationBarTitleDisplayMode(.inline)
            .formToolbar(isSaving: isSaving, onCancel: { dismiss() }, onSave: save)
            // A different direction means a different kind of category.
            .onChange(of: direction) { categoryId = nil }
            .onChange(of: startsOn) { if endsOn < startsOn { endsOn = startsOn } }
        }
    }

    private func save() {
        guard !isSaving, let ledger = model.ledger, let account else { return }
        let minorUnits: Int64
        switch positiveAmount(amount, currency: account.currency) {
        case .refused(let why):
            problem = why
            return
        case .read(let read):
            minorUnits = read
        }
        let name = label.trimmingCharacters(in: .whitespaces).isEmpty ? (category?.name ?? "") : label.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else {
            problem = "Say what it is, like “Rent”, or pick a category."
            return
        }
        let now = Date()
        let series = NewRecurringDto(
            accountId: account.id,
            direction: direction,
            amount: MoneyDto(minorUnits: minorUnits, currency: account.currency),
            categoryId: category?.id,
            label: name,
            counterparty: nil,
            freq: freq,
            interval: UInt16(interval),
            startsOn: model.words.isoDay(startsOn),
            endsOn: hasEnd ? model.words.isoDay(endsOn) : nil,
            // Reckoned for good at the offset the person is at now, as Android does.
            offsetSeconds: Int32(model.words.calendar.timeZone.secondsFromGMT(for: now))
        )
        isSaving = true
        problem = nil
        Task {
            do {
                try await ledger.createRecurring(series, today: now)
                dismiss()
            } catch {
                problem = refusalOr(error, "The repeating payment was not added. Try again.")
                isSaving = false
            }
        }
    }
}
