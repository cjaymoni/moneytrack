import MoneytrackKit
import SwiftUI

/// The shared ledger: starting or joining one, and once in one, how its syncs are going,
/// inviting, and leaving. Every step and every word comes from `SharingModel`.
struct SharingScreen: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Group {
            if let sharing = model.sharing {
                SharingForm(sharing: sharing)
            } else {
                List {
                    Section { Text(sharingNotSetUp).foregroundStyle(Palette.ink) }
                        .listRowBackground(Palette.surface)
                }
                .paperForm()
            }
        }
        .navigationTitle("Shared ledger")
    }
}

/// The sheets this screen opens, one at a time.
private enum SharingSheet: Identifiable {
    /// Sharing the Drive folder with a Google account; `isStarting` right after founding.
    case email(isStarting: Bool)
    case invite
    case join
    case picker(PickerRequest)

    var id: String {
        switch self {
        case .email: return "email"
        case .invite: return "invite"
        case .join: return "join"
        case .picker(let request): return "picker-\(request.id)"
        }
    }
}

private struct SharingForm: View {
    let sharing: SharingModel
    @Environment(AppModel.self) private var model
    @State private var sheet: SharingSheet?
    @State private var isAskingToLeave = false
    @State private var done: String?

    var body: some View {
        List {
            switch sharing.phase {
            case .loading:
                Section { ProgressView().frame(maxWidth: .infinity) }
                    .listRowBackground(Palette.surface)
            case .notShared:
                notShared
            case .shared(let shared):
                sharedSections(shared)
            }
            if let done {
                Section { Text(done).foregroundStyle(Palette.ink).accessibilityAddTraits(.updatesFrequently) }
                    .listRowBackground(Palette.surface)
            }
            FormProblem(text: sheet == nil ? sharing.problem : nil)
        }
        .paperForm()
        .task { await sharing.refresh() }
        .sheet(item: $sheet) { shown in
            sheetView(shown)
        }
        .confirmationDialog("Leave the shared ledger?", isPresented: $isAskingToLeave, titleVisibility: .visible) {
            Button("Leave", role: .destructive, action: leave)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(leaveWarning)
        }
        #if DEBUG
        // `-sharingOpen join` opens the joining sheet, so it can be checked without a tap.
        .task { if UserDefaults.standard.string(forKey: "sharingOpen") == "join" { sheet = .join } }
        #endif
    }

    // MARK: Not shared

    private var notShared: some View {
        Section {
            Button(sharing.isWorking ? "Starting…" : "Start a shared ledger", action: start)
                .disabled(sharing.isWorking)
            Button("Join a shared ledger") { open(.join) }
                .disabled(sharing.isWorking)
        } footer: {
            Text("Share this ledger with another phone, through a folder in the Google Drive of whoever starts it. What's in the folder is locked, so only the phones in the shared ledger can read it.")
        }
        .tint(Palette.action)
        .listRowBackground(Palette.surface)
    }

    // MARK: Shared

    @ViewBuilder
    private func sharedSections(_ shared: SharedLedgerDto) -> some View {
        if sharing.needsSignIn {
            Section {
                Text(signInAgainText).foregroundStyle(Palette.ink)
                Button("Sign in to Google") { Task { await sharing.signInAgain() } }
                    .disabled(sharing.isWorking)
            }
            .tint(Palette.action)
            .listRowBackground(Palette.surface)
        }
        if sharing.isPickNeeded {
            Section {
                Text(pickNeededText).foregroundStyle(Palette.ink)
                Button(sharing.lastSyncAt == nil ? "Pick the shared files" : "Pick the shared files again", action: openPicker)
                    .disabled(sharing.isWorking)
            }
            .tint(Palette.action)
            .listRowBackground(Palette.surface)
        }
        Section {
            Text(slotsText(shared)).foregroundStyle(Palette.ink)
            VStack(alignment: .leading, spacing: 6) {
                Text(lastSyncText(sharing.lastSyncAt, now: Date(), words: model.words)).foregroundStyle(Palette.ink)
                ForEach(sharing.lastSyncLines, id: \.self) { line in
                    Text(line).font(.subheadline).foregroundStyle(Palette.ink2)
                }
            }
            if let syncProblem = sharing.syncProblem {
                Text(syncProblem).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.vermilion)
            }
            Button(sharing.isSyncing ? "Syncing…" : "Sync now") { Task { await sharing.syncNow() } }
                .disabled(sharing.isSyncing || sharing.isPickNeeded)
            if sharing.isPickNeeded {
                Text(pickFirstText).font(.subheadline).foregroundStyle(Palette.ink3)
            }
        } header: {
            Text("Status")
        }
        .tint(Palette.action)
        .listRowBackground(Palette.surface)
        Section {
            Button("Invite someone") { open(.invite) }
            Button("Share the folder with another Google account") { open(.email(isStarting: false)) }
        } header: {
            Text("Inviting")
        } footer: {
            Text("Share the folder with the Google account of the person you're inviting first, then show them the invitation.")
        }
        .tint(Palette.action)
        .disabled(sharing.isWorking)
        .listRowBackground(Palette.surface)
        Section {
            Button(leaveLabel, role: .destructive) { isAskingToLeave = true }
                .disabled(sharing.isWorking)
        }
        .listRowBackground(Palette.surface)
    }

    // MARK: Sheets

    @ViewBuilder
    private func sheetView(_ shown: SharingSheet) -> some View {
        switch shown {
        case .email(let isStarting):
            EmailSheet(sharing: sharing, isStarting: isStarting) { email in
                if let email { done = "Shared with \(email). Google emails them about it." }
                sheet = .invite
            }
        case .invite:
            InviteSheet(sharing: sharing)
        case .join:
            JoinSheet(sharing: sharing) { request in
                sheet = request.map(SharingSheet.picker)
            }
        case .picker(let request):
            PickerSheet(request: request) { answer in
                sheet = nil
                Task { await sharing.picked(answer) }
            }
        }
    }

    /// Leaving waits for a sync that holds the ledger, and says so.
    private var leaveLabel: String {
        guard sharing.isLeaving else { return "Leave the shared ledger" }
        return sharing.isSyncing ? waitingForSync : "Leaving…"
    }

    private func open(_ next: SharingSheet) {
        done = nil
        sharing.problem = nil
        sheet = next
    }

    private func start() {
        done = nil
        Task {
            if await sharing.startSharedLedger() { sheet = .email(isStarting: true) }
        }
    }

    private func openPicker() {
        done = nil
        Task {
            if let request = await sharing.pickerRequest() { sheet = .picker(request) }
        }
    }

    private func leave() {
        done = nil
        Task {
            if await sharing.leave() { done = "This phone has left the shared ledger. Everything it had is still here." }
        }
    }
}

/// The Picker in a sheet, closed by its answer or by Cancel.
private struct PickerSheet: View {
    let request: PickerRequest
    let onAnswer: (PickerAnswer) -> Void

    var body: some View {
        NavigationStack {
            PickerWebView(request: request, onAnswer: onAnswer)
                .ignoresSafeArea(edges: .bottom)
                .navigationTitle("Pick the shared files")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel") { onAnswer(.cancelled) } }
                }
        }
        .interactiveDismissDisabled()
    }
}
