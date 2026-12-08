import SwiftUI
import UIKit
import VisionKit

/// The camera, reading the first QR code it sees and handing its text over once.
///
/// VisionKit's scanner needs a phone from 2018 on and the camera allowed; `isUsable` says
/// whether it can run here, and the joining screen offers an invitation file when it cannot.
struct QRScanner: UIViewControllerRepresentable {
    /// Called once, with the code's text.
    let onScanned: (String) -> Void
    /// Called if the camera would not start, with why, for the log.
    let onFailed: (String) -> Void

    /// Whether this phone can scan, and the person has allowed the camera.
    @MainActor
    static var isUsable: Bool { DataScannerViewController.isSupported && DataScannerViewController.isAvailable }

    func makeCoordinator() -> Coordinator { Coordinator(onScanned: onScanned) }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            qualityLevel: .balanced,
            recognizesMultipleItems: false,
            isHighFrameRateTrackingEnabled: false,
            isHighlightingEnabled: true
        )
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        guard !scanner.isScanning, !context.coordinator.isDone else { return }
        do {
            try scanner.startScanning()
        } catch {
            onFailed("the camera would not start scanning: \(error.localizedDescription)")
        }
    }

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
        scanner.stopScanning()
    }

    @MainActor
    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        private let onScanned: (String) -> Void
        private(set) var isDone = false

        init(onScanned: @escaping (String) -> Void) {
            self.onScanned = onScanned
        }

        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            guard !isDone else { return }
            for item in items {
                guard case .barcode(let barcode) = item, let text = barcode.payloadStringValue, !text.isEmpty else { continue }
                isDone = true
                scanner.stopScanning()
                onScanned(text)
                return
            }
        }
    }
}

/// Hides `content` while the screen is recorded, mirrored or shared, and while the app is not
/// in front, where the app switcher would keep a picture of it. For the invitation's QR code,
/// which holds the shared ledger's key in the clear.
struct CaptureShield<Content: View>: View {
    @ViewBuilder let content: () -> Content
    @Environment(\.scenePhase) private var scenePhase
    @State private var isCaptured = false

    var body: some View {
        ZStack {
            if isCaptured || scenePhase != .active {
                Label(isCaptured ? "Hidden while the screen is recorded or shared" : "Hidden while Moneytrack is in the background",
                      systemImage: "eye.slash")
                    .font(.subheadline)
                    .foregroundStyle(Palette.ink2)
                    .multilineTextAlignment(.center)
            } else {
                content()
            }
        }
        .background(CaptureWatcher(isCaptured: $isCaptured))
    }
}

/// Reports whether the window's screen is being captured, as its traits change.
private struct CaptureWatcher: UIViewRepresentable {
    @Binding var isCaptured: Bool

    func makeUIView(context: Context) -> CaptureView {
        let view = CaptureView()
        view.onChange = { isCaptured = $0 }
        return view
    }

    func updateUIView(_ view: CaptureView, context: Context) {}

    final class CaptureView: UIView {
        var onChange: ((Bool) -> Void)?

        override init(frame: CGRect) {
            super.init(frame: frame)
            isUserInteractionEnabled = false
            registerForTraitChanges([UITraitSceneCaptureState.self]) { (view: CaptureView, _: UITraitCollection) in
                view.report()
            }
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            report()
        }

        private func report() {
            let isCaptured = traitCollection.sceneCaptureState == .active
            // Told after this layout pass: changing SwiftUI state inside one is not allowed.
            DispatchQueue.main.async { [onChange] in onChange?(isCaptured) }
        }
    }
}
