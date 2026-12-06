import MoneytrackKit
import SwiftUI

/// Sets a budget, or changes or removes one. A new budget picks what it caps, how often it
/// renews and its currency; a budget already set changes only its limit and warning, from
/// this period on, because earlier periods keep what they were measured against.
struct BudgetSheet: View {
    /// The budget being changed, or nil to set a new one.
    let editing: BudgetViewDto?

    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var categoryId: String?
    @State private var period: BudgetPeriod = .monthly
    @State private var currency: String?
    @State private var limit = ""
    @State private var warnAtBps = defaultWarnBps
    @State private var problem: String?
    @State private var isSaving = false
    @State private var isConfirmingRemove = false

    private var chosenCurrency: String {
        editing?.budget.cap.currency ?? currency ?? model.currencies.first ?? "GHS"
    }

    var body: some View {
        NavigationStack {
            Form {
                if let editing {
                    Section {
                        LabeledContent("For", value: editing.name)
                        LabeledContent("Renews", value: periodName(editing.budget.period))
                    }
                    .listRowBackground(Palette.surface)
                } else {
                    Section {
                        Picker("For", selection: $categoryId) {
                            Text("All spending").tag(String?.none)
                            ForEach(spendingCategories, id: \.id) { category in
                                Text(fullName(category, categoriesById)).tag(Optional(category.id))
                            }
                        }
                        Picker("Renews", selection: $period) {
                            ForEach([BudgetPeriod.weekly, .monthly, .yearly], id: \.self) { Text(periodName($0)).tag($0) }
                        }
                    }
                    .listRowBackground(Palette.surface)
                }
                Section {
                    HStack {
                        TextField("Limit", text: $limit)
                            .keyboardType(.decimalPad)
                            .font(.body.monospacedDigit())
                            .accessibilityLabel("Limit in \(chosenCurrency)")
                        if editing == nil, model.currencies.count > 1 {
                            Picker("Currency", selection: Binding(get: { chosenCurrency }, set: { currency = $0 })) {
                                ForEach(model.currencies, id: \.self) { Text($0).tag($0) }
                            }
                            .labelsHidden()
                            .fixedSize()
                        } else {
                            Text(chosenCurrency).foregroundStyle(Palette.ink3)
                        }
                    }
                    Picker("Warn me", selection: $warnAtBps) {
                        ForEach(warnChoices, id: \.self) { Text(warnLabel($0)).tag($0) }
                    }
                } footer: {
                    Text(footer)
                }
                .listRowBackground(Palette.surface)
                FormProblem(text: problem)
                if editing != nil {
                    Section {
                        Button("Remove budget", role: .destructive) { isConfirmingRemove = true }
                            .disabled(isSaving)
                    }
                    .listRowBackground(Palette.surface)
                }
            }
            .paperForm()
            .navigationTitle(editing == nil ? "New budget" : "Change budget")
            .navigationBarTitleDisplayMode(.inline)
            .formToolbar(isSaving: isSaving, onCancel: { dismiss() }, onSave: save)
            .confirmationDialog("Remove this budget?", isPresented: $isConfirmingRemove, titleVisibility: .visible) {
                Button("Remove budget", role: .destructive, action: remove)
            } message: {
                Text("Your spending stays as it is. Only the limit goes.")
            }
            .onAppear(perform: fill)
        }
    }

    private var footer: String {
        guard let editing else { return "Only spending in \(chosenCurrency) counts against it." }
        return "A new limit counts from this \(periodNoun(editing.budget.period)) on. Earlier ones keep theirs."
    }

    private var categoriesById: [String: CategoryDto] {
        Dictionary(model.categories.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    private var spendingCategories: [CategoryDto] { ordered(model.categories, kind: .expense) }

    private func fill() {
        guard let editing, limit.isEmpty else { return }
        limit = editing.budget.cap.plainText
        warnAtBps = Int(editing.budget.warnAtBps)
    }

    private func save() {
        guard !isSaving, let ledger = model.ledger else { return }
        let currency = chosenCurrency
        let minorUnits: Int64
        switch positiveAmount(limit, currency: currency) {
        case .refused(let why):
            problem = why
            return
        case .read(let amount):
            minorUnits = amount
        }
        let cap = MoneyDto(minorUnits: minorUnits, currency: currency)
        isSaving = true
        problem = nil
        Task {
            do {
                if let editing {
                    try await ledger.changeBudget(editing.budget.id, cap: cap, warnAtBps: warnAtBps, today: Date())
                } else {
                    try await ledger.createBudget(categoryId: categoryId, period: period, cap: cap, warnAtBps: warnAtBps, today: Date())
                }
                dismiss()
            } catch {
                problem = refusalOr(error, editing == nil ? "The budget was not set. Try again." : "The limit was not changed. Try again.")
                isSaving = false
            }
        }
    }

    private func remove() {
        guard let editing, let ledger = model.ledger else { return }
        isSaving = true
        problem = nil
        Task {
            do {
                try await ledger.deleteBudget(editing.budget.id)
                dismiss()
            } catch {
                problem = "The budget was not removed. Try again."
                isSaving = false
            }
        }
    }
}
