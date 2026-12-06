import MoneytrackKit
import SwiftUI

/// "Balance wrong? Correct it": what is really in one account now, and the one adjustment
/// that makes the ledger agree, which can be taken back while the sheet is open.
struct CountSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var accountId: String?
    @State private var typed = ""
    @State private var balance: MoneyDto?
    @State private var result: CountResult?
    @State private var problem: String?
    @State private var isBusy = false
    @FocusState private var isTyping: Bool

    private var accounts: [AccountDto] { model.accounts.filter { $0.archivedAt == nil } }
    private var account: AccountDto? { accounts.first { $0.id == accountId } ?? model.account ?? model.defaultAccount }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Account", selection: Binding(get: { account?.id ?? "" }, set: { choose($0) })) {
                        ForEach(accounts, id: \.id) { Text($0.name).tag($0.id) }
                    }
                    LabeledContent("Balance here") {
                        Text(balance.map { "\(balanceText($0)) \($0.currency)" } ?? "…")
                            .font(.body.monospacedDigit())
                            .foregroundStyle(Palette.ink2)
                    }
                }
                .listRowBackground(Palette.surface)
                Section {
                    TextField("What's actually in it now", text: $typed)
                        .keyboardType(.numbersAndPunctuation)
                        .autocorrectionDisabled()
                        .font(.body.monospacedDigit())
                        .focused($isTyping)
                        .submitLabel(.done)
                        .onSubmit(count)
                        .accessibilityLabel("What's actually in \(account?.name ?? "it") now, in \(account?.currency ?? "")")
                } footer: {
                    Text("Check your wallet, MoMo or bank app. If it's different from the balance here, one adjustment is added so the two match. Below zero for an overdrawn account.")
                }
                .listRowBackground(Palette.surface)
                if let result {
                    Section {
                        Text(result.sentence).foregroundStyle(Palette.ink)
                            .accessibilityAddTraits(.updatesFrequently)
                        if case .adjusted = result {
                            Button(isBusy ? "Taking it back…" : "Undo", action: undo)
                                .disabled(isBusy)
                                .tint(Palette.action)
                        }
                    }
                    .listRowBackground(Palette.surface)
                }
                FormProblem(text: problem)
            }
            .paperForm()
            .navigationTitle("Correct the balance")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(result == nil ? "Cancel" : "Done") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    if isBusy {
                        ProgressView()
                    } else {
                        Button("Update", action: count).bold().tint(Palette.action).disabled(typed.isEmpty || account == nil)
                    }
                }
            }
            .task(id: account?.id) { await readBalance() }
            .onAppear { isTyping = true }
        }
    }

    private func choose(_ id: String) {
        accountId = id
        result = nil
        problem = nil
    }

    private func readBalance() async {
        guard let account, let ledger = model.ledger else { return }
        do {
            balance = try await ledger.balance(of: account.id, basis: .confirmed)
        } catch {
            balance = nil
            problem = "The balance could not be read. Close this and try again."
        }
    }

    /// Counts the account at what was typed, writing one adjustment if the two differ.
    private func count() {
        guard !isBusy, let account, let ledger = model.ledger else { return }
        let minorUnits: Int64
        switch anyAmount(typed, currency: account.currency) {
        case .refused(let why):
            problem = why
            return
        case .read(let read):
            minorUnits = read
        }
        isBusy = true
        problem = nil
        Task {
            do {
                let found = try await ledger.reconcile(accountId: account.id, counted: MoneyDto(minorUnits: minorUnits, currency: account.currency))
                result = CountResult(found)
                typed = ""
                await readBalance()
            } catch {
                problem = refusalOr(error, "The balance was not updated. Try again.")
            }
            isBusy = false
        }
    }

    /// Takes back the adjustment the last count wrote.
    private func undo() {
        guard !isBusy, case .adjusted(_, _, _, let adjustmentId) = result, let ledger = model.ledger else { return }
        isBusy = true
        problem = nil
        Task {
            do {
                try await ledger.deleteTransaction(adjustmentId)
                result = .undone
                await readBalance()
            } catch {
                problem = "It was not taken back. Try again."
            }
            isBusy = false
        }
    }
}
