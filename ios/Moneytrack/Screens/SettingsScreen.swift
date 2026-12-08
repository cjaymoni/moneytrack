import MoneytrackKit
import os
import SwiftUI
import UniformTypeIdentifiers

/// Settings: appearance, the shared ledger, backing up and restoring, and erasing everything
/// on this phone.
struct SettingsScreen: View {
    @Environment(AppModel.self) private var model
    @AppStorage(appearanceKey) private var appearance = Appearance.auto.rawValue
    @State private var isBackingUp = false
    @State private var isPickingBackup = false
    @State private var restoring: URL?
    @State private var isAskingToErase = false
    @State private var isErasing = false
    @State private var done: String?
    @State private var problem: String?

    var body: some View {
        List {
            Section("Appearance") {
                Picker("Appearance", selection: $appearance) {
                    ForEach(Appearance.allCases, id: \.self) { Text($0.label).tag($0.rawValue) }
                }
                .pickerStyle(.segmented)
                .listRowBackground(Color.clear)
            }
            Section {
                NavigationLink("Shared ledger") { SharingScreen() }
                    .foregroundStyle(Palette.ink)
            } footer: {
                Text("Share this ledger with another phone through Google Drive.")
            }
            .listRowBackground(Palette.surface)
            Section {
                Button("Back up now") { isBackingUp = true }.tint(Palette.action)
                Button("Restore from a backup") { isPickingBackup = true }.tint(Palette.action)
            } header: {
                Text("Backups")
            } footer: {
                Text("\(lastBackupText(model.lastBackup, now: Date(), words: model.words)) A backup is one encrypted file, locked with a passphrase you choose. Keep it off this phone, in Files or iCloud Drive.")
            }
            .listRowBackground(Palette.surface)
            if let done {
                Section { Text(done).foregroundStyle(Palette.ink).accessibilityAddTraits(.updatesFrequently) }
                    .listRowBackground(Palette.surface)
            }
            FormProblem(text: problem)
            Section {
                Button(isErasing ? "Erasing…" : "Erase everything…", role: .destructive) { isAskingToErase = true }
                    .disabled(isErasing)
            } footer: {
                Text(eraseHelp)
            }
            .listRowBackground(Palette.surface)
        }
        .paperForm()
        .navigationTitle("Settings")
        #if DEBUG
        // `-eraseAtLaunch YES` erases on open, so the whole erase can be checked without a tap.
        .task { if UserDefaults.standard.bool(forKey: "eraseAtLaunch") { erase() } }
        #endif
        .sheet(isPresented: $isBackingUp) {
            BackupSheet { savedAt in
                model.recordBackup(at: savedAt)
                done = "Backup saved. Keep the passphrase somewhere safe."
            }
        }
        .sheet(item: $restoring) { picked in
            RestoreSheet(picked: picked, onRestored: { summary in
                done = "Restored. \(summary)"
            }, onFailed: { said in
                problem = said
            })
        }
        .fileImporter(isPresented: $isPickingBackup, allowedContentTypes: [.data, .item]) { result in
            switch result {
            case .success(let url): copyPicked(url)
            case .failure: problem = "That file could not be opened."
            }
        }
        .confirmationDialog("Erase everything on this phone?", isPresented: $isAskingToErase, titleVisibility: .visible) {
            Button("Erase everything", role: .destructive, action: erase)
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("\(lastBackupText(model.lastBackup, now: Date(), words: model.words)) \(eraseWarning)")
        }
    }

    /// Copies the picked file into the app's own temporary folder: the store reads plain
    /// paths, and restoring brings the copy up to date in place, so it must be one to spare.
    private func copyPicked(_ url: URL) {
        done = nil
        problem = nil
        let isScoped = url.startAccessingSecurityScopedResource()
        defer { if isScoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
            guard size <= mostBackupBytes else {
                problem = "That file is far too large to be a Moneytrack backup."
                return
            }
            let copy = FileManager.default.temporaryDirectory.appendingPathComponent("restore-\(UUID().uuidString).\(backupExtension)")
            try FileManager.default.copyItem(at: url, to: copy)
            restoring = copy
        } catch {
            problem = "That file could not be read. Try again."
        }
    }

    private func erase() {
        isErasing = true
        done = nil
        problem = nil
        Task {
            if let failed = await model.eraseEverything() { model.notice = failed }
            isErasing = false
        }
    }
}

/// Where the appearance choice is kept; the app reads it at its root.
let appearanceKey = "appearance"

extension URL: @retroactive Identifiable {
    public var id: String { absoluteString }
}

/// Backing up: a passphrase typed twice, then the encrypted file saved where the person
/// chooses. The passphrase lives only in this sheet's memory, and only until it is used.
private struct BackupSheet: View {
    let onSaved: (Date) -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var passphrase = ""
    @State private var confirmation = ""
    @State private var made: BackupFile?
    @State private var isSaving = false
    @State private var problem: String?
    @State private var isMaking = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    SecureField("Passphrase", text: $passphrase).textContentType(.newPassword)
                    SecureField("Passphrase again", text: $confirmation).textContentType(.newPassword)
                } footer: {
                    Text("At least \(Ledger.fewestPassphraseCharacters) characters. \(passphraseWarning)")
                }
                .listRowBackground(Palette.surface)
                FormProblem(text: problem)
            }
            .paperForm()
            .navigationTitle("Back up")
            .navigationBarTitleDisplayMode(.inline)
            .formToolbar(save: "Back up", isSaving: isMaking, onCancel: { dismiss() }, onSave: make)
            .interactiveDismissDisabled(isMaking)
            .fileExporter(isPresented: $isSaving, document: made, contentType: .data,
                          defaultFilename: backupFileName(Date(), words: model.words)) { result in
                switch result {
                case .success:
                    onSaved(Date())
                    dismiss()
                case .failure:
                    problem = "The backup was not saved. Try again."
                }
                made = nil
            }
            // Closing the save dialog without choosing lets go of the made backup too.
            .onChange(of: isSaving) { if !isSaving { made = nil } }
        }
    }

    /// Writes the backup to a temporary file, reads it back for the save dialog, and removes it.
    private func make() {
        if let refused = passphraseProblem(passphrase, confirmation: confirmation, fewest: Ledger.fewestPassphraseCharacters) {
            problem = refused
            return
        }
        guard let ledger = model.ledger, !isMaking else { return }
        isMaking = true
        problem = nil
        let chosen = passphrase
        Task {
            let scratch = FileManager.default.temporaryDirectory.appendingPathComponent("backup-\(UUID().uuidString).\(backupExtension)")
            defer { try? FileManager.default.removeItem(at: scratch) }
            do {
                _ = try await ledger.backUp(to: scratch, passphrase: chosen)
                made = BackupFile(data: try Data(contentsOf: scratch))
                passphrase = ""
                confirmation = ""
                isSaving = true
            } catch {
                problem = backupRefusal(error, "The backup was not made. Try again.")
            }
            isMaking = false
        }
    }
}

/// An encrypted backup on its way to the save dialog.
private struct BackupFile: FileDocument {
    static let readableContentTypes: [UTType] = [.data]
    let data: Data

    init(data: Data) { self.data = data }

    init(configuration: ReadConfiguration) throws {
        guard let contents = configuration.file.regularFileContents else { throw CocoaError(.fileReadCorruptFile) }
        data = contents
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: data) }
}

/// Restoring: the picked file's passphrase, what it holds, then whether to replace everything
/// on this phone with it. The copy of the file goes when the sheet does.
private struct RestoreSheet: View {
    let picked: URL
    let onRestored: (String) -> Void
    /// The restore failed and is over, as on Android; what to say on Settings.
    let onFailed: (String) -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var passphrase = ""
    /// The passphrase that opened the file, between reading it and restoring it.
    @State private var unlockedWith: String?
    @State private var summary: BackupSummaryDto?
    /// Rows the restore would send this phone's shared ledger, once it has said so: asking
    /// whether to go ahead. Nothing has changed yet.
    @State private var sharingRows: UInt32?
    @State private var problem: String?
    @State private var isBusy = false

    /// Where restore failures are recorded for whoever debugs them.
    nonisolated private static let log = Logger(subsystem: "gh.moneytrack.app", category: "backups")

    var body: some View {
        NavigationStack {
            Form {
                if let summary {
                    Section {
                        Text(backupSummaryText(summary, words: model.words)).foregroundStyle(Palette.ink)
                    } footer: {
                        Text("Restoring replaces everything on this phone with what the backup holds. What's here now that isn't in the backup will be gone.")
                    }
                    .listRowBackground(Palette.surface)
                    if let sharingRows {
                        Section("Share what's in this backup?") {
                            Text(shareWarning(sharingRows)).foregroundStyle(Palette.ink)
                        }
                        .listRowBackground(Palette.surface)
                    }
                } else {
                    Section {
                        SecureField("The backup's passphrase", text: $passphrase).textContentType(.password).onSubmit(unlock)
                    }
                    .listRowBackground(Palette.surface)
                }
                // A restore waits for a sync that holds the ledger; say so rather than spin.
                if isBusy, unlockedWith != nil, model.sharing?.isSyncing == true {
                    Section { Text(waitingForSync).foregroundStyle(Palette.ink2) }
                        .listRowBackground(Palette.surface)
                }
                FormProblem(text: problem)
            }
            .paperForm()
            .navigationTitle("Restore")
            .navigationBarTitleDisplayMode(.inline)
            .formToolbar(save: saveLabel, isSaving: isBusy, onCancel: { dismiss() }, onSave: saveAction)
            .interactiveDismissDisabled(isBusy)
            .onDisappear { try? FileManager.default.removeItem(at: picked) }
        }
    }

    private var saveLabel: String {
        if summary == nil { return "Open" }
        return sharingRows == nil ? "Replace everything" : "Restore and share"
    }

    private var saveAction: () -> Void {
        if summary == nil { return unlock }
        return sharingRows == nil ? restore : restoreSharing
    }

    private func unlock() {
        guard !isBusy else { return }
        guard !passphrase.isEmpty else {
            problem = "Enter the backup's passphrase."
            return
        }
        isBusy = true
        problem = nil
        let tried = passphrase
        Task {
            do {
                summary = try await Ledger.inspectBackup(at: picked, passphrase: tried)
                unlockedWith = tried
                passphrase = ""
            } catch StoreError.Unreadable {
                problem = wrongPassphrase
            } catch {
                problem = backupRefusal(error, "That backup could not be read. Try again.")
            }
            isBusy = false
        }
    }

    private func restored(_ summary: BackupSummaryDto) async {
        unlockedWith = nil
        await model.reload()
        onRestored(backupSummaryText(summary, words: model.words))
        dismiss()
    }

    private func restore() { restoring(isSharingAgreed: false) }

    private func restoreSharing() { restoring(isSharingAgreed: true) }

    private func restoring(isSharingAgreed: Bool) {
        guard !isBusy, let unlockedWith, let summary, let ledger = model.ledger else { return }
        isBusy = true
        problem = nil
        let picked = picked
        Task {
            let outcome = await restoreOutcome(
                isSharingAgreed: isSharingAgreed,
                log: { Self.log.error("\($0, privacy: .private)") }
            ) { isAgreed in
                if isAgreed {
                    _ = try await ledger.restoreSharingUnsent(from: picked, passphrase: unlockedWith)
                } else {
                    _ = try await ledger.restore(from: picked, passphrase: unlockedWith)
                }
            }
            switch outcome {
            case .restored:
                // Reading the ledger again also covers a restore the screens were not told of.
                await restored(summary)
            case .askToShare(let rows):
                // Nothing changed: ask, keeping the copy and its passphrase for the answer.
                sharingRows = rows
            case .failed(let said):
                self.unlockedWith = nil
                onFailed(said)
                dismiss()
            }
            isBusy = false
        }
    }
}
