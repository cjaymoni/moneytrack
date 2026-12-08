import MoneytrackKit
import os
import SwiftUI
import UniformTypeIdentifiers

/// Where the sharing sheets record what failed on this side. Never a code, passphrase or token.
private let sheetLog = Logger(subsystem: "gh.moneytrack.app", category: "sharing")

/// Sharing the ledger's Drive folder with the Google account of the person being invited.
struct EmailSheet: View {
    let sharing: SharingModel
    /// Right after the ledger was started, when the footer says it is ready.
    let isStarting: Bool
    /// Shared with this address, or `nil` when skipped: either way the invitation is next.
    let onShared: (String?) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var email = ""

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Their Google account's email", text: $email)
                        .keyboardType(.emailAddress)
                        .textContentType(.emailAddress)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .onSubmit(share)
                } footer: {
                    Text(isStarting
                         ? "Your shared ledger is ready. Share its Google Drive folder with the person you're inviting; Google emails them about it."
                         : "Google emails them about it. They can then join with an invitation from this phone.")
                }
                .listRowBackground(Palette.surface)
                if isStarting {
                    Section {
                        Button("Skip — it's my own account", action: skip)
                            .tint(Palette.action)
                            .disabled(sharing.isWorking)
                    } footer: {
                        Text("For another phone signed in to this same Google account: it can reach the folder already.")
                    }
                    .listRowBackground(Palette.surface)
                }
                FormProblem(text: sharing.problem)
            }
            .paperForm()
            .navigationTitle("Share the folder")
            .navigationBarTitleDisplayMode(.inline)
            .formToolbar(save: "Share", isSaving: sharing.isWorking, onCancel: cancel, onSave: share)
            .interactiveDismissDisabled(sharing.isWorking)
        }
    }

    private func cancel() {
        sharing.problem = nil
        dismiss()
    }

    private func skip() {
        sharing.problem = nil
        onShared(nil)
    }

    private func share() {
        let address = email.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            if await sharing.share(email: address) { onShared(address) }
        }
    }
}

/// The invitation: a QR code to scan, or, when the other phone cannot scan, a sealed file to
/// send and words to say. Both unlock the shared ledger, so both are hidden from screen
/// recordings and the app switcher, and the sheet closes itself after a few minutes. Nothing
/// here is kept: the code and the words go when the sheet does, and so does the file.
struct InviteSheet: View {
    let sharing: SharingModel
    @Environment(\.dismiss) private var dismiss
    @State private var code: CGImage?
    @State private var sealed: InvitationFile?

    var body: some View {
        NavigationStack {
            Form {
                if let sealed {
                    sealedSections(sealed)
                } else {
                    codeSections
                }
                FormProblem(text: sharing.problem)
            }
            .paperForm()
            .navigationTitle("Invite someone")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() }.tint(Palette.action) }
            }
            .task { await load() }
            .task { await closeAfterAWhile() }
            .onDisappear { forget() }
        }
    }

    private var codeSections: some View {
        Group {
            Section {
                CaptureShield {
                    if let code {
                        Image(decorative: code, scale: 1)
                            .interpolation(.none)
                            .resizable()
                            .scaledToFit()
                            .padding(16)
                            .background(Color.white, in: RoundedRectangle(cornerRadius: 8))
                            .accessibilityLabel("Invitation code")
                    } else {
                        ProgressView()
                    }
                }
                .frame(maxWidth: 300, minHeight: 300)
                .frame(maxWidth: .infinity)
            } footer: {
                Text(invitationCodeNote)
            }
            .listRowBackground(Palette.surface)
            Section {
                Button("Can't scan?", action: seal)
                    .tint(Palette.action)
                    .disabled(sharing.isWorking)
            } footer: {
                Text("Make a file to send instead, opened with words you tell them.")
            }
            .listRowBackground(Palette.surface)
        }
    }

    private func sealedSections(_ sealed: InvitationFile) -> some View {
        Group {
            Section {
                CaptureShield {
                    Text(sealed.invitation.passphrase)
                        .font(.title2.weight(.semibold).monospaced())
                        .foregroundStyle(Palette.ink)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                }
            } header: {
                Text("Tell them these words")
            } footer: {
                Text(invitationPassphraseNote)
            }
            .listRowBackground(Palette.surface)
            Section {
                ShareLink(item: sealed.file, preview: SharePreview("Moneytrack invitation")) {
                    Label("Send the invitation file", systemImage: "square.and.arrow.up")
                }
                .tint(Palette.action)
            }
            .listRowBackground(Palette.surface)
        }
    }

    private func load() async {
        guard let text = await sharing.invitationCode() else { return }
        guard let image = qrCodeImage(for: text) else {
            sheetLog.error("draw the invitation code failed: CoreImage made no image of \(text.count) characters")
            sharing.problem = "The code couldn't be drawn. Use Can't scan? instead."
            return
        }
        code = image
    }

    private func closeAfterAWhile() async {
        do {
            try await Task.sleep(for: invitationShownFor)
        } catch {
            // Cancelled: the sheet closed first.
            return
        }
        dismiss()
    }

    private func seal() {
        Task {
            guard let made = await sharing.sealInvitation() else { return }
            do {
                sealed = try InvitationFile(made)
            } catch {
                sheetLog.error("save the sealed invitation for sending failed: \(String(describing: error), privacy: .private)")
                sharing.problem = "The invitation file couldn't be made. Try again."
            }
        }
    }

    private func forget() {
        code = nil
        sealed?.remove()
        sealed = nil
    }
}

/// A sealed invitation, its bytes in a file of their own for `ShareLink`.
private struct InvitationFile {
    /// The words and the bytes; it never prints the words.
    let invitation: SealedInvitation
    let file: URL

    /// Writes the bytes to a new folder in the temporary directory, protected while the phone
    /// is locked.
    init(_ sealed: SealedInvitation) throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("invitation-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        file = folder.appendingPathComponent(invitationFileName)
        try sealed.sealed.write(to: file, options: [.completeFileProtection, .withoutOverwriting])
        invitation = sealed
    }

    func remove() {
        do {
            try FileManager.default.removeItem(at: file.deletingLastPathComponent())
        } catch {
            sheetLog.error("remove the sealed invitation's file failed: \(String(describing: error), privacy: .private)")
        }
    }
}

/// Joining: a scanned code, or an invitation file and its words. Says first that joining shares
/// what is on this phone. Once joined, signs in for the Picker while still on screen, so Google's
/// sign-in has a sheet to show over.
struct JoinSheet: View {
    let sharing: SharingModel
    /// Joined; what to open the Picker with, or `nil` if signing in for it failed.
    let onJoined: (PickerRequest?) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var step = Step.choosing
    @State private var isImporting = false
    @State private var passphrase = ""
    /// What went wrong on this side, before the store was asked.
    @State private var problem: String?

    private enum Step {
        case choosing
        case scanning
        case typing(Data)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Text(joinWarning).foregroundStyle(Palette.ink)
                }
                .listRowBackground(Palette.surface)
                switch step {
                case .choosing: choosing
                case .scanning: scanning
                case .typing: typing
                }
                FormProblem(text: problem ?? sharing.problem)
            }
            .paperForm()
            .navigationTitle("Join a shared ledger")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar }
            .interactiveDismissDisabled(sharing.isWorking)
            .fileImporter(isPresented: $isImporting, allowedContentTypes: [.data, .item]) { result in
                switch result {
                case .success(let url): read(url)
                case .failure(let error):
                    sheetLog.error("open an invitation file failed: \(String(describing: error), privacy: .private)")
                    problem = "That file could not be opened."
                }
            }
        }
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .cancellationAction) {
            Button("Cancel") {
                sharing.problem = nil
                dismiss()
            }
        }
        if case .typing = step {
            ToolbarItem(placement: .confirmationAction) {
                if sharing.isWorking {
                    ProgressView()
                } else {
                    Button("Join", action: joinSealed)
                        .bold()
                        .tint(Palette.action)
                        .disabled(!count.isReady)
                }
            }
        }
    }

    private var choosing: some View {
        Section {
            Button("Scan the code", action: scan)
            Button("Open an invitation file") {
                problem = nil
                isImporting = true
            }
        } footer: {
            Text("On the phone already sharing, open Shared ledger and tap Invite someone.")
        }
        .tint(Palette.action)
        .listRowBackground(Palette.surface)
    }

    private var scanning: some View {
        Section {
            if sharing.isWorking {
                ProgressView("Joining…").frame(maxWidth: .infinity, minHeight: 320)
            } else {
                QRScanner(onScanned: join(code:)) { reason in
                    sheetLog.error("scan an invitation failed: \(reason, privacy: .public)")
                    problem = "The camera couldn't start. Open an invitation file instead."
                    step = .choosing
                }
                .frame(height: 320)
                .listRowInsets(EdgeInsets())
            }
        } footer: {
            Text("Point the camera at the code on the other phone.")
        }
        .listRowBackground(Palette.surface)
    }

    private var count: PassphraseCount { PassphraseCount(passphrase, expected: Ledger.invitationPassphraseWordCount) }

    private var typing: some View {
        Section {
            // The words are typed as they were said: nothing may swap one for another.
            TextField("The words they told you", text: $passphrase, axis: .vertical)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .keyboardType(.asciiCapable)
                .lineLimit(2...4)
                .onSubmit { if count.isReady { joinSealed() } }
            Text(count.text)
                .font(.subheadline)
                .foregroundStyle(count.typed > count.expected ? Palette.vermilion : Palette.ink3)
                .accessibilityAddTraits(.updatesFrequently)
        } footer: {
            Text("Capitals and spaces don't matter.")
        }
        .listRowBackground(Palette.surface)
    }

    private func scan() {
        problem = nil
        guard QRScanner.isUsable else {
            problem = "This phone can't scan here, or Moneytrack isn't allowed to use the camera. Allow it in the Settings app, or open an invitation file instead."
            return
        }
        step = .scanning
    }

    /// Reads the picked file into memory: an invitation is small, and nothing of it is kept.
    private func read(_ url: URL) {
        problem = nil
        let isScoped = url.startAccessingSecurityScopedResource()
        defer { if isScoped { url.stopAccessingSecurityScopedResource() } }
        do {
            // Capped as it is read: a file's stated size may be missing or wrong.
            guard let contents = try readCapped(url, most: mostInvitationBytes) else {
                problem = "That file is far too large to be a Moneytrack invitation."
                return
            }
            step = .typing(contents)
        } catch {
            sheetLog.error("read an invitation file failed: \(String(describing: error), privacy: .private)")
            problem = "That file could not be read. Try again."
        }
    }

    private func join(code: String) {
        Task {
            guard await sharing.join(code: code) else {
                step = .choosing
                return
            }
            onJoined(await sharing.pickerRequest())
        }
    }

    private func joinSealed() {
        guard case .typing(let sealed) = step, count.isReady else { return }
        let words = passphrase
        Task {
            guard await sharing.join(sealed: sealed, passphrase: words) else { return }
            passphrase = ""
            onJoined(await sharing.pickerRequest())
        }
    }
}
