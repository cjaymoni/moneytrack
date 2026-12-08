import GoogleSignIn
import MoneytrackKit
import SwiftUI

/// The iPhone app: the Security Thread world on SwiftUI, every figure from `mt-core`.
@main
struct MoneytrackApp: App {
    @State private var model = AppModel()
    @AppStorage(appearanceKey) private var appearance = Appearance.auto.rawValue
    @Environment(\.scenePhase) private var scenePhase

    init() {
        Figures.register()
    }

    /// Light or dark as chosen in Settings; nil follows the phone.
    private var colorScheme: ColorScheme? {
        switch Appearance(stored: appearance) {
        case .auto: return nil
        case .light: return .light
        case .dark: return .dark
        }
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .task { await model.start() }
                .preferredColorScheme(colorScheme)
                // Google's sign-in returns through the reversed-client URL scheme.
                .onOpenURL { GIDSignIn.sharedInstance.handle($0) }
                .onChange(of: scenePhase) { _, phase in
                    // The phone may have been away for hours: catch up as it comes back.
                    if phase == .active { Task { await model.sharing?.syncOnForeground() } }
                }
        }
    }
}
