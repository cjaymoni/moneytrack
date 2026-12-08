import MoneytrackKit
import SwiftUI

/// The app's sections in a floating glass tab bar. On iOS 26 the tab bar's accessory holds
/// New entry and the count of alerts to check, within thumb reach; before it, the same two
/// sit in a capsule above the bar.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @State private var isAdding = false
    @State private var section: Section = Section.atLaunch

    /// The app's top-level sections, one per tab.
    enum Section: String, Hashable {
        case ledger, outlook, budgets, you

        /// Ledger, unless a debug build was launched with `-startTab <name>`.
        static var atLaunch: Section {
            #if DEBUG
            UserDefaults.standard.string(forKey: "startTab").flatMap(Section.init(rawValue:)) ?? .ledger
            #else
            .ledger
            #endif
        }
    }

    var body: some View {
        switch model.phase {
        case .opening:
            ProgressView("Opening the ledger…")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Palette.paper)
        case .failed(let reason):
            VStack(spacing: 16) {
                Text(reason).multilineTextAlignment(.center).foregroundStyle(Palette.ink)
                Button("Try again") { Task { await model.start() } }
                    .buttonStyle(.bordered)
            }
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Palette.paper)
        case .open:
            tabs
                .sheet(isPresented: $isAdding) {
                    EntrySheet()
                        .presentationDetents([.large])
                        .paperSheetBackground()
                }
                .sheet(item: Binding(get: { model.checking }, set: { model.checking = $0 })) { line in
                    CheckSheet(line: line)
                        .presentationDetents([.height(520), .large])
                        .paperSheetBackground()
                }
                #if DEBUG
                .task { openSheetAtLaunch() }
                #endif
                .alert("Something went wrong", isPresented: Binding(get: { model.notice != nil }, set: { if !$0 { model.notice = nil } })) {
                    Button("OK") { model.notice = nil }
                } message: {
                    Text(model.notice ?? "")
                }
        }
    }

    #if DEBUG
    /// A debug build launched with `-openSheet entry` or `-openSheet check` opens that sheet,
    /// so screenshots of it can be taken without a tap.
    private func openSheetAtLaunch() {
        switch UserDefaults.standard.string(forKey: "openSheet") {
        case "entry": isAdding = true
        case "check": model.checking = model.waiting.first
        default: break
        }
    }
    #endif

    private var tabs: some View {
        TabView(selection: $section) {
            LedgerScreen()
                .signInStrip()
                .tabItem { Label("Ledger", systemImage: "line.3.horizontal") }
                .tag(Section.ledger)
            OutlookScreen()
                .signInStrip()
                .tabItem { Label("Outlook", systemImage: "chart.line.flattrend.xyaxis") }
                .tag(Section.outlook)
            BudgetsScreen()
                .signInStrip()
                .tabItem { Label("Budgets", systemImage: "text.alignleft") }
                .tag(Section.budgets)
            YouScreen()
                .signInStrip()
                .tabItem { Label("You", systemImage: "person") }
                .tag(Section.you)
        }
        .tint(Palette.action)
        .modifier(EntryAccessory(
            canAdd: !model.accounts.isEmpty,
            waiting: model.waitingCount,
            onAdd: { isAdding = true },
            onCheck: { model.checking = model.waiting.first }
        ))
    }
}

extension View {
    /// "Sign in to Google again to keep sharing", above the tab bar, while an automatic sync
    /// needs the person: they may never open the shared ledger's screen to see it there.
    func signInStrip() -> some View { modifier(SignInStrip()) }
}

/// The strip itself, with the button that signs in and syncs.
private struct SignInStrip: ViewModifier {
    @Environment(AppModel.self) private var model

    func body(content: Content) -> some View {
        content.safeAreaInset(edge: .bottom) {
            if let sharing = model.sharing, sharing.needsSignIn {
                HStack(spacing: 12) {
                    Text(signInAgainText)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(Palette.plum)
                    Spacer(minLength: 0)
                    Button("Sign in") { Task { await sharing.signInAgain() } }
                        .font(.subheadline.weight(.bold))
                        .tint(Palette.plum)
                        .disabled(sharing.isWorking)
                }
                .padding(.horizontal, 16)
                .frame(minHeight: 44)
                .background(Palette.plumWash, in: RoundedRectangle(cornerRadius: 14))
                .padding(.horizontal, 16)
                .padding(.bottom, 6)
            }
        }
    }
}

/// New entry and the alerts to check, side by side with a hairline between.
private struct EntryAccessory: ViewModifier {
    let canAdd: Bool
    let waiting: Int
    let onAdd: () -> Void
    let onCheck: () -> Void

    func body(content: Content) -> some View {
        if #available(iOS 26.0, *) {
            content.tabViewBottomAccessory { buttons }
        } else {
            content.safeAreaInset(edge: .bottom) {
                buttons
                    .frame(height: 48)
                    .background(.regularMaterial, in: Capsule())
                    .padding(.horizontal, 16)
                    .padding(.bottom, 4)
            }
        }
    }

    private var buttons: some View {
        HStack(spacing: 0) {
            Button(action: onAdd) {
                Label("New entry", systemImage: "plus")
                    .font(.system(size: 15, weight: .semibold))
                    .frame(maxWidth: .infinity, minHeight: 44)
            }
            .disabled(!canAdd)
            Rectangle().fill(.primary.opacity(0.18)).frame(width: 1, height: 22)
            Button(action: onCheck) {
                HStack(spacing: 8) {
                    if waiting > 0 {
                        Text("\(waiting)")
                            .font(.system(size: 13, weight: .bold))
                            .foregroundStyle(PlumDot.ink)
                            .padding(.horizontal, 6)
                            .frame(minWidth: 22, minHeight: 22)
                            .background(Palette.plum, in: Capsule())
                    }
                    Text(waiting > 0 ? "to check" : "All checked").font(.system(size: 15, weight: .semibold))
                }
                .frame(maxWidth: .infinity, minHeight: 44)
            }
            .disabled(waiting == 0)
            .accessibilityLabel(waiting == 1 ? "1 alert to check" : "\(waiting) alerts to check")
        }
        .foregroundStyle(.primary)
        .padding(.horizontal, 6)
    }
}

/// The count's ink on the plum dot: white by day, near-black on the dark scheme's lighter plum.
private enum PlumDot {
    static let ink = Color(light: .white, dark: Color(red: 27 / 255, green: 13 / 255, blue: 34 / 255))
}
