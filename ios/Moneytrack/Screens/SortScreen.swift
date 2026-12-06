import MoneytrackKit
import SwiftUI

/// Sort into categories: rows filed under nothing, grouped by who they were with, each group
/// filed at once and, unless told not to, remembered for future rows from the same payee.
struct SortScreen: View {
    /// The last filing, for its Undo.
    private struct Filed: Equatable {
        let count: Int
        let payee: String
        let categoryName: String
        let ids: [String]
    }

    /// How many of a group's rows show before "and N earlier".
    private static let rowsShown = 4

    @Environment(AppModel.self) private var model
    @State private var groups: [PayeeGroup]?
    @State private var forgetting: Set<String> = []
    @State private var filed: Filed?
    @State private var problem: String?
    @State private var isBusy = false

    var body: some View {
        List {
            Section {
                Text("Transactions with no category, grouped by who they were with. Choose a category to file the whole group at once.")
                    .font(.subheadline)
                    .foregroundStyle(Palette.ink2)
            }
            .listRowBackground(Palette.surface)
            if let filed {
                Section {
                    Text("Filed \(filed.count) from \(filed.payee) under \(filed.categoryName).")
                        .foregroundStyle(Palette.ink)
                        .accessibilityAddTraits(.updatesFrequently)
                    Button("Undo", action: undo).disabled(isBusy).tint(Palette.action)
                }
                .listRowBackground(Palette.surface)
            }
            FormProblem(text: problem)
            if let groups {
                if groups.isEmpty {
                    Section {
                        Text("Everything has a category.").foregroundStyle(Palette.ink2)
                    }
                    .listRowBackground(Palette.surface)
                }
                ForEach(groups) { group in groupSection(group) }
            } else {
                Section { ProgressView().frame(maxWidth: .infinity) }.listRowBackground(Color.clear)
            }
        }
        .paperForm()
        .navigationTitle("Sort into categories")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: model.revision) { await read() }
    }

    private func groupSection(_ group: PayeeGroup) -> some View {
        let choices = ordered(model.categories, kind: kindFor(group.direction))
        let byId = Dictionary(uniqueKeysWithValues: model.categories.map { ($0.id, $0) })
        return Section {
            ForEach(group.rows.prefix(Self.rowsShown), id: \.id) { row in
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(row.label).foregroundStyle(Palette.ink)
                        Text([model.words.short(instant(row.bookedAt)), model.accountName(row.accountId)].compactMap { $0 }.joined(separator: " · "))
                            .font(.subheadline).foregroundStyle(Palette.ink3)
                    }
                    Spacer(minLength: 8)
                    Text(signedText(row.amount, row.direction)).font(.body.monospacedDigit())
                        .foregroundStyle(row.direction == .in ? Palette.income : Palette.ink)
                }
                .accessibilityElement(children: .combine)
            }
            if group.rows.count > Self.rowsShown {
                Text("and \(group.rows.count - Self.rowsShown) earlier").font(.subheadline).foregroundStyle(Palette.ink3)
            }
            Toggle("File future ones from \(group.payee) the same way", isOn: Binding(
                get: { !forgetting.contains(group.id) },
                set: { remember in if remember { forgetting.remove(group.id) } else { forgetting.insert(group.id) } }
            ))
            .tint(Palette.action)
            if choices.isEmpty {
                Text(group.direction == .out ? "No spending categories yet." : "No income categories yet.").foregroundStyle(Palette.ink3)
            } else {
                Menu {
                    ForEach(choices, id: \.id) { category in
                        Button(fullName(category, byId)) { file(group, under: category, named: fullName(category, byId)) }
                    }
                } label: {
                    Label("File under…", systemImage: "tray.and.arrow.down")
                        .font(.body.weight(.semibold))
                }
                .disabled(isBusy)
                .tint(Palette.action)
            }
        } header: {
            VStack(alignment: .leading, spacing: 2) {
                Text(group.payee).font(.headline).foregroundStyle(Palette.ink).textCase(nil)
                Text(groupSummary(group)).font(.subheadline).foregroundStyle(Palette.ink3).textCase(nil)
            }
        }
        .listRowBackground(Palette.surface)
    }

    private func read() async {
        guard let ledger = model.ledger else { return }
        do {
            groups = groupByPayee(try await ledger.uncategorised())
        } catch {
            problem = "The transactions to sort could not be read. Go back and try again."
        }
    }

    /// Files the whole group, learning the payee unless told not to. A group bigger than one
    /// filing allows goes in batches, the rule learned with the first.
    private func file(_ group: PayeeGroup, under category: CategoryDto, named name: String) {
        let ids = group.rows.map(\.id)
        let lesson = forgetting.contains(group.id) ? nil : group.lesson
        run("Those were not filed. Try again.") { ledger in
            for (index, batch) in batches(ids).enumerated() {
                try await ledger.fileMany(batch, under: category.id, remember: index == 0 ? lesson : nil)
            }
            filed = Filed(count: ids.count, payee: group.payee, categoryName: name, ids: ids)
        }
    }

    /// Takes the last filing back; the rule it learned stays. If one of its rows has since
    /// been deleted it can no longer be undone as one, and the offer goes.
    private func undo() {
        guard let last = filed else { return }
        run("That was not undone. Try again.") { ledger in
            do {
                for batch in batches(last.ids) { try await ledger.fileMany(batch, under: nil, remember: nil) }
                filed = nil
            } catch StoreError.NotFound {
                filed = nil
                problem = "That filing can't be undone any more: one of its transactions has since been deleted."
            }
        }
    }

    private func batches(_ ids: [String]) -> [[String]] {
        stride(from: 0, to: ids.count, by: mostFiled).map { Array(ids[$0..<min($0 + mostFiled, ids.count)]) }
    }

    /// Runs one write, holding every other until it ends.
    private func run(_ fallback: String, _ work: @escaping (Ledger) async throws -> Void) {
        guard !isBusy, let ledger = model.ledger else { return }
        isBusy = true
        problem = nil
        Task {
            do {
                try await work(ledger)
            } catch {
                problem = refusalOr(error, fallback)
            }
            isBusy = false
        }
    }
}
