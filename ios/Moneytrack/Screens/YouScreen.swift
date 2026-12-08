import MoneytrackKit
import SwiftUI

/// The person's own corner: their accounts, the standing pieces behind the ledger (repeating
/// payments, categories, statement imports), and where the data lives.
struct YouScreen: View {
    @Environment(AppModel.self) private var model
    @State private var isOpeningAccount = false
    @State private var isImporting = false
    @State private var isReporting = false
    @State private var path: [Pushed] = []

    /// The screens pushed from here.
    private enum Pushed: String, Hashable {
        case recurring, categories, sort, spending, trends, settings, sharing
    }

    var body: some View {
        NavigationStack(path: $path) {
            List {
                Section("Accounts") {
                    ForEach(model.accounts, id: \.id) { account in
                        LabeledContent {
                            Text(account.currency).foregroundStyle(Palette.ink3)
                        } label: {
                            Text(account.name).foregroundStyle(Palette.ink)
                            Text(kindName(account.kind)).foregroundStyle(Palette.ink3)
                        }
                    }
                    Button("Open an account") { isOpeningAccount = true }
                        .tint(Palette.action)
                }
                .listRowBackground(Palette.surface)
                Section("Looking back") {
                    NavigationLink("Spending by category", value: Pushed.spending)
                    NavigationLink("Money over time", value: Pushed.trends)
                    Button("Export a report") { isReporting = true }.tint(Palette.action)
                }
                .foregroundStyle(Palette.ink)
                .listRowBackground(Palette.surface)
                Section("Setting up") {
                    NavigationLink("Repeating payments", value: Pushed.recurring)
                    NavigationLink("Categories", value: Pushed.categories)
                    NavigationLink("Sort into categories", value: Pushed.sort)
                    Button("Import a statement") { isImporting = true }
                        .tint(Palette.action)
                }
                .foregroundStyle(Palette.ink)
                .listRowBackground(Palette.surface)
                Section {
                    NavigationLink("Settings", value: Pushed.settings)
                }
                .foregroundStyle(Palette.ink)
                .listRowBackground(Palette.surface)
                Section {
                    Text("Everything stays on this phone, in an encrypted file only this phone can open.")
                        .font(.footnote)
                        .foregroundStyle(Palette.ink2)
                }
                .listRowBackground(Palette.surface)
            }
            .scrollContentBackground(.hidden)
            .background(Palette.paper)
            .navigationTitle("You")
            .sheet(isPresented: $isOpeningAccount) { NewAccountSheet() }
            .sheet(isPresented: $isImporting) { ImportSheet() }
            .sheet(isPresented: $isReporting) { ReportSheet() }
            .opensAtLaunch("report", $isReporting)
            .navigationDestination(for: Pushed.self) { screen in
                switch screen {
                case .recurring: RecurringScreen()
                case .categories: CategoriesScreen()
                case .sort: SortScreen()
                case .spending: SpendingScreen()
                case .trends: TrendsScreen()
                case .settings: SettingsScreen()
                case .sharing: SharingScreen()
                }
            }
            #if DEBUG
            .task { openAtLaunch() }
            #endif
        }
    }

    #if DEBUG
    /// A debug build launched with `-youOpen recurring|categories|sort|spending|trends|settings|sharing|import` opens that screen,
    /// so screenshots of it can be taken without a tap.
    private func openAtLaunch() {
        switch UserDefaults.standard.string(forKey: "youOpen") {
        case "import": isImporting = true
        case let name?: path = Pushed(rawValue: name).map { [$0] } ?? []
        case nil: break
        }
    }
    #endif
}
