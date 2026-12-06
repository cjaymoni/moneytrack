import MoneytrackKit
import SwiftUI

/// The categories, money out then money in, each heading with the ones inside it: adding one,
/// renaming one, and deleting one with somewhere for its rows to go.
struct CategoriesScreen: View {
    @Environment(AppModel.self) private var model
    @State private var isAdding = false
    @State private var renaming: CategoryDto?
    @State private var newName = ""
    @State private var deleting: CategoryDto?

    var body: some View {
        List {
            section("Money out", kind: .expense)
            section("Money in", kind: .income)
        }
        .paperForm()
        .navigationTitle("Categories")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { isAdding = true } label: { Image(systemName: "plus") }
                    .accessibilityLabel("New category")
            }
        }
        .sheet(isPresented: $isAdding) { NewCategorySheet() }
        .opensAtLaunch("category", $isAdding)
        .sheet(item: $deleting) { DeleteCategorySheet(category: $0) }
        .alert("Rename category", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } }), presenting: renaming) { category in
            TextField("Name", text: $newName)
            Button("Cancel", role: .cancel) {}
            Button("Rename") { rename(category) }
        }
    }

    @ViewBuilder
    private func section(_ title: String, kind: CategoryKind) -> some View {
        let categories = ordered(model.categories, kind: kind)
        Section(title) {
            if categories.isEmpty {
                Text("None yet.").foregroundStyle(Palette.ink3)
            }
            ForEach(categories) { category in
                Text(category.name)
                    .foregroundStyle(Palette.ink)
                    .padding(.leading, category.parentId == nil ? 0 : 20)
                    .accessibilityLabel(category.parentId == nil ? category.name : "\(category.name), inside \(parentName(category))")
                    .swipeActions {
                        Button("Delete", role: .destructive) { deleting = category }
                        Button("Rename") { startRenaming(category) }.tint(Palette.ink2)
                    }
                    .contextMenu {
                        Button("Rename", systemImage: "pencil") { startRenaming(category) }
                        Button("Delete", systemImage: "trash", role: .destructive) { deleting = category }
                    }
            }
        }
        .listRowBackground(Palette.surface)
    }

    private func parentName(_ category: CategoryDto) -> String {
        model.categories.first { $0.id == category.parentId }?.name ?? ""
    }

    private func startRenaming(_ category: CategoryDto) {
        newName = category.name
        renaming = category
    }

    private func rename(_ category: CategoryDto) {
        let name = newName.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty, name != category.name else { return }
        model.write("The category was not renamed. Try again.") { _ = try await $0.renameCategory(category.id, name: name) }
    }
}

/// Adds a category for money out or in, at the top level or inside another of the same kind.
private struct NewCategorySheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var kind: CategoryKind = .expense
    @State private var name = ""
    @State private var parentId: String?
    @State private var problem: String?
    @State private var isSaving = false

    /// Only one level of nesting: a parent is a top-level category of the same kind.
    private var parents: [CategoryDto] { ordered(model.categories, kind: kind).filter { $0.parentId == nil } }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Kind", selection: $kind) {
                        Text("Money out").tag(CategoryKind.expense)
                        Text("Money in").tag(CategoryKind.income)
                    }
                    .pickerStyle(.segmented)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
                }
                Section {
                    TextField("Name, like Trotro", text: $name)
                        .textInputAutocapitalization(.words)
                    Picker("Inside", selection: $parentId) {
                        Text("Nothing, its own heading").tag(String?.none)
                        ForEach(parents) { Text($0.name).tag(Optional($0.id)) }
                    }
                }
                .listRowBackground(Palette.surface)
                FormProblem(text: problem)
            }
            .paperForm()
            .navigationTitle("New category")
            .navigationBarTitleDisplayMode(.inline)
            .formToolbar(save: "Add", isSaving: isSaving, onCancel: { dismiss() }, onSave: save)
            .onChange(of: kind) { parentId = nil }
        }
    }

    private func save() {
        guard !isSaving, let ledger = model.ledger else { return }
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else {
            problem = "Give it a name, like “Trotro”."
            return
        }
        isSaving = true
        problem = nil
        Task {
            do {
                try await ledger.createCategory(name: trimmed, kind: kind, parentId: parentId)
                dismiss()
            } catch {
                problem = refusalOr(error, "The category was not added. Try again.")
                isSaving = false
            }
        }
    }
}

/// Deletes a category, asking where its rows, repeating payments and rules go: another
/// category of the same kind, or none, in which case its rules go too.
private struct DeleteCategorySheet: View {
    let category: CategoryDto

    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var moveTo: String?
    @State private var problem: String?
    @State private var isSaving = false

    /// Somewhere else of the same kind: not itself, and not one inside it, which goes with it.
    private var destinations: [CategoryDto] {
        ordered(model.categories, kind: category.kind).filter { $0.id != category.id && $0.parentId != category.id }
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Move its entries to", selection: $moveTo) {
                        Text("No category").tag(String?.none)
                        ForEach(destinations) { Text($0.name).tag(Optional($0.id)) }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                } header: {
                    Text("Move its entries to")
                } footer: {
                    Text(moveTo == nil
                         ? "Its entries and repeating payments are left with no category, and its rules are removed."
                         : "Its entries, repeating payments and rules move across.")
                }
                .listRowBackground(Palette.surface)
                FormProblem(text: problem)
            }
            .paperForm()
            .navigationTitle("Delete \(category.name)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .destructiveAction) {
                    if isSaving {
                        ProgressView()
                    } else {
                        Button("Delete", role: .destructive, action: delete).tint(Palette.vermilion)
                    }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func delete() {
        guard !isSaving, let ledger = model.ledger else { return }
        isSaving = true
        problem = nil
        Task {
            do {
                try await ledger.deleteCategory(category.id, moveTo: moveTo)
                dismiss()
            } catch {
                problem = refusalOr(error, "The category was not deleted. Try again.")
                isSaving = false
            }
        }
    }
}
