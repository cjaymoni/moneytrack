import MoneytrackKit
import SwiftUI

/// What is wrong with a form, said under it in vermilion and read out as it appears.
struct FormProblem: View {
    let text: String?

    var body: some View {
        if let text {
            Section {
                Text(text)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.vermilion)
                    .accessibilityAddTraits(.updatesFrequently)
            }
            .listRowBackground(Palette.surface)
        }
    }
}

extension View {
    /// The paper-backed grouped form every management screen and sheet uses.
    func paperForm() -> some View {
        scrollContentBackground(.hidden)
            .background(Palette.paper)
    }

    /// A sheet's Cancel and its one tinted Save, the Save held while `isSaving`.
    func formToolbar(save title: String = "Save", isSaving: Bool, onCancel: @escaping () -> Void, onSave: @escaping () -> Void) -> some View {
        toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: onCancel) }
            ToolbarItem(placement: .confirmationAction) {
                if isSaving {
                    ProgressView()
                } else {
                    Button(title, action: onSave).bold().tint(Palette.action)
                }
            }
        }
    }
}

extension View {
    /// In a debug build launched with `-openForm <name>`, presents the form behind `isOpen`
    /// once this view appears, so screenshots of it can be taken without a tap. Does nothing
    /// in a release build.
    func opensAtLaunch(_ name: String, _ isOpen: Binding<Bool>) -> some View {
        #if DEBUG
        task {
            if UserDefaults.standard.string(forKey: "openForm") == name { isOpen.wrappedValue = true }
        }
        #else
        self
        #endif
    }
}
