import MoneytrackKit
import SwiftUI
import UniformTypeIdentifiers

/// Reads a bank or mobile-money statement into the lines waiting to be checked. An OFX file
/// needs nothing more; a CSV file needs its columns named, starting from the mapping this
/// account used last time or a guess from the header, with the first lines shown as they will
/// read so a wrong column is caught before anything is imported.
struct ImportSheet: View {
    /// Where an import is up to.
    private enum Stage {
        case empty
        case csv(name: String?, bytes: Data, delimiter: CsvDelimiter, rows: [[String]])
        case ofx(name: String?, bytes: Data)
        case done(name: String?, imported: ImportedDto)
    }

    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var accountId: String?
    @State private var stage: Stage = .empty
    @State private var form = MappingForm()
    @State private var problem: String?
    @State private var isBusy = false
    @State private var isPicking = false

    private var accounts: [AccountDto] { model.accounts.filter { $0.archivedAt == nil } }
    private var account: AccountDto? { accounts.first { $0.id == accountId } ?? model.defaultAccount }

    var body: some View {
        NavigationStack {
            Form {
                if case .done(let name, let imported) = stage {
                    done(name: name, imported: imported)
                } else {
                    Section {
                        Picker("Into", selection: Binding(get: { account?.id ?? "" }, set: { accountId = $0 })) {
                            ForEach(accounts, id: \.id) { Text($0.name).tag($0.id) }
                        }
                    } footer: {
                        Text("Lines are read into To check, each with a suggested category. Nothing reaches the ledger until you add it.")
                    }
                    .listRowBackground(Palette.surface)
                    switch stage {
                    case .empty:
                        Section {
                            Button("Choose a statement file") { isPicking = true }
                                .disabled(account == nil || isBusy)
                        } footer: {
                            Text("A CSV or OFX file your bank or mobile-money provider exports, up to \(mostStatementBytes / 1_048_576) MB.")
                        }
                        .listRowBackground(Palette.surface)
                    case .ofx(let name, _):
                        Section {
                            LabeledContent("File", value: name ?? "Statement")
                            Text("An OFX statement names its own columns, so there is nothing to choose.")
                                .foregroundStyle(Palette.ink2)
                        }
                        .listRowBackground(Palette.surface)
                    case .csv(let name, _, let delimiter, let rows):
                        csvSections(name: name, delimiter: delimiter, rows: rows)
                    case .done:
                        EmptyView()
                    }
                    FormProblem(text: problem)
                }
            }
            .paperForm()
            .navigationTitle("Import a statement")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar }
            .fileImporter(isPresented: $isPicking, allowedContentTypes: Self.statementTypes) { result in
                switch result {
                case .success(let url): pick(url)
                case .failure: problem = "That file could not be opened."
                }
            }
            .interactiveDismissDisabled(isBusy)
            #if DEBUG
            .task {
                // `-importFile <path>` reads that file as if it had been picked.
                if let path = UserDefaults.standard.string(forKey: "importFile") { pick(URL(fileURLWithPath: path)) }
            }
            #endif
        }
    }

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        if case .done = stage {
            ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() }.bold().tint(Palette.action) }
        } else {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(isBusy) }
            ToolbarItem(placement: .confirmationAction) {
                if isBusy {
                    ProgressView()
                } else if case .empty = stage {
                    EmptyView()
                } else {
                    Button("Import", action: importStatement).bold().tint(Palette.action)
                }
            }
        }
    }

    // MARK: CSV columns

    @ViewBuilder
    private func csvSections(name: String?, delimiter: CsvDelimiter, rows: [[String]]) -> some View {
        let columns = columnNames(rows, form: form)
        Section {
            LabeledContent("File", value: name ?? "Statement")
            Picker("Cells split on", selection: Binding(get: { delimiter }, set: { resplit(on: $0) })) {
                ForEach([CsvDelimiter.comma, .semicolon, .tab, .pipe], id: \.self) { Text(delimiterName($0)).tag($0) }
            }
            Stepper("Lines above the header: \(form.skipRows)", value: $form.skipRows, in: 0...max(rows.count - 1, 0))
            Toggle("First line names the columns", isOn: $form.hasHeader).tint(Palette.action)
            Button("Choose another file") { startOver() }.disabled(isBusy)
        }
        .listRowBackground(Palette.surface)
        Section("Columns") {
            columnPicker("Date", selection: $form.date, columns: columns)
            Picker("Dates read", selection: $form.dateFormat) {
                ForEach([CsvDateFormat.dayMonthYear, .monthDayYear, .yearMonthDay], id: \.self) { Text(dateFormatName($0)).tag($0) }
            }
            columnPicker("Description", selection: $form.label, columns: columns)
            Toggle("Money in and out in separate columns", isOn: $form.isSplit).tint(Palette.action)
            if form.isSplit {
                columnPicker("Money in", selection: $form.moneyIn, columns: columns)
                columnPicker("Money out", selection: $form.moneyOut, columns: columns)
            } else {
                columnPicker("Amount", selection: $form.amount, columns: columns)
            }
            columnPicker("Payee", selection: $form.counterparty, columns: columns, isOptional: true)
            columnPicker("Reference", selection: $form.reference, columns: columns, isOptional: true)
            columnPicker("Balance", selection: $form.balance, columns: columns, isOptional: true)
        }
        .listRowBackground(Palette.surface)
        Section {
            let samples = sampleLines(rows, form: form)
            if samples.isEmpty {
                Text("No lines below the header yet.").foregroundStyle(Palette.ink3)
            }
            ForEach(Array(samples.enumerated()), id: \.offset) { _, line in
                HStack(alignment: .firstTextBaseline) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(line.label.isEmpty ? "No description" : line.label).foregroundStyle(Palette.ink)
                        Text(line.date.isEmpty ? "No date" : line.date).font(.subheadline).foregroundStyle(Palette.ink3)
                    }
                    Spacer(minLength: 8)
                    Text(line.amount.isEmpty ? "No amount" : line.amount).font(.body.monospacedDigit()).foregroundStyle(Palette.ink)
                }
                .accessibilityElement(children: .combine)
            }
        } header: {
            Text("How the first lines read")
        } footer: {
            Text("Check the date, description and money each sit where they should before importing.")
        }
        .listRowBackground(Palette.surface)
    }

    private func columnPicker(_ title: String, selection: Binding<Int?>, columns: [String], isOptional: Bool = false) -> some View {
        Picker(title, selection: selection) {
            Text(isOptional ? "None" : "Choose").tag(Int?.none)
            ForEach(Array(columns.enumerated()), id: \.offset) { index, name in Text(name).tag(Optional(index)) }
        }
    }

    // MARK: Done

    @ViewBuilder
    private func done(name: String?, imported: ImportedDto) -> some View {
        Section {
            Text(importSummary(imported)).font(.body.weight(.semibold)).foregroundStyle(Palette.ink)
            if imported.added > 0 {
                Text("The new lines are waiting under To check.").foregroundStyle(Palette.ink2)
            }
        } header: {
            Text(name ?? "Statement")
        }
        .listRowBackground(Palette.surface)
        let left = problemLines(imported)
        if !left.isEmpty {
            Section("Left out") {
                ForEach(left, id: \.self) { Text($0).font(.subheadline).foregroundStyle(Palette.ink2) }
            }
            .listRowBackground(Palette.surface)
        }
    }

    // MARK: Actions

    /// CSV and OFX, by type and by extension: banks label OFX files loosely.
    private static let statementTypes: [UTType] = [.commaSeparatedText, .plainText, .text]
        + ["ofx", "qfx", "csv"].compactMap { UTType(filenameExtension: $0) }

    private func pick(_ url: URL) {
        guard let account, let ledger = model.ledger else { return }
        run("That file could not be read. Try again.") {
            let isScoped = url.startAccessingSecurityScopedResource()
            defer { if isScoped { url.stopAccessingSecurityScopedResource() } }
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
            guard size <= mostStatementBytes else {
                problem = "That file is larger than \(mostStatementBytes / 1_048_576) MB. Export a shorter stretch of dates and import each part."
                return
            }
            let bytes = try Data(contentsOf: url)
            let name = url.lastPathComponent
            switch statementFormat(name: name, bytes: bytes) {
            case .ofx:
                stage = .ofx(name: name, bytes: bytes)
            case .csv:
                let sniffed = try await ledger.previewCsv(accountId: account.id, content: bytes)
                // The account's own delimiter is tried before the guess, which only counts
                // which separator appears most.
                var asSaved: CsvPreviewDto?
                if let saved = sniffed.savedMapping, saved.delimiter != sniffed.delimiter {
                    asSaved = try await ledger.previewCsv(accountId: account.id, content: bytes, delimiter: saved.delimiter)
                }
                let start = csvStart(sniffed: sniffed, asSaved: asSaved)
                form = start.form
                stage = .csv(name: name, bytes: bytes, delimiter: start.delimiter, rows: start.rows)
            }
        }
    }

    /// Splits the file again on another delimiter; the columns are guessed afresh.
    private func resplit(on delimiter: CsvDelimiter) {
        guard case .csv(let name, let bytes, _, _) = stage, let account, let ledger = model.ledger else { return }
        run("That file could not be read. Try again.") {
            let preview = try await ledger.previewCsv(accountId: account.id, content: bytes, delimiter: delimiter)
            form = guessForm(preview.rows)
            stage = .csv(name: name, bytes: bytes, delimiter: preview.delimiter, rows: preview.rows)
        }
    }

    private func importStatement() {
        guard let account, let ledger = model.ledger else { return }
        let request: (name: String?, bytes: Data, format: StatementFormat, mapping: CsvMappingDto?)
        switch stage {
        case .ofx(let name, let bytes):
            request = (name, bytes, .ofx, nil)
        case .csv(let name, let bytes, let delimiter, _):
            switch checkForm(form, delimiter: delimiter) {
            case .incomplete(let why):
                problem = why
                return
            case .ready(let mapping):
                request = (name, bytes, .csv, mapping)
            }
        default:
            return
        }
        run("The statement was not imported. Nothing has changed; try again.") {
            let imported = try await ledger.importStatement(
                accountId: account.id, fileName: request.name, format: request.format,
                content: request.bytes, mapping: request.mapping, today: Date(), calendar: model.words.calendar
            )
            stage = .done(name: request.name, imported: imported)
        }
    }

    private func startOver() {
        guard !isBusy else { return }
        problem = nil
        form = MappingForm()
        stage = .empty
    }

    /// Runs one action, holding every other until it ends; a failure is said in the form.
    private func run(_ fallback: String, _ work: @escaping () async throws -> Void) {
        guard !isBusy else { return }
        isBusy = true
        problem = nil
        Task {
            do {
                try await work()
            } catch let gone as StoreError {
                if case .NotFound = gone {
                    problem = "That account is no longer there. Choose another."
                } else {
                    problem = refusalOr(gone, fallback)
                }
            } catch {
                problem = fallback
            }
            isBusy = false
        }
    }
}
