import MoneytrackKit
import os
import SwiftUI
import WebKit

/// Google's Picker, in the page both apps bundle (`shared/google-picker/picker.html`), for the
/// person joining to pick every one of the shared ledger's files once.
///
/// The page is loaded from the app's resources under an https base URL, `openPicker` is called
/// once it has loaded, and its one answer arrives on the `picker` message handler. A page that
/// fails to load answers as a failure, so the sheet always closes with something to say.
///
/// The view holds a Drive token, so it is kept to its job: the page and every window it opens
/// stay on the page itself and Google's Picker and sign-in hosts (`isPickerNavigationAllowed`;
/// frames inside them load freely, as on Android), and an answer is taken only from the page's
/// own main frame (`isPickerMessageTrusted`).
struct PickerWebView: UIViewRepresentable {
    let request: PickerRequest
    /// Called once, with the page's answer or the load's failure.
    let onAnswer: (PickerAnswer) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(request: request, onAnswer: onAnswer) }

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        // Nothing the Picker's pages store outlives the sheet: the token is handed over each
        // time, and no Google cookies are left behind in the app.
        configuration.websiteDataStore = .nonPersistent()
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = true
        configuration.userContentController.add(WeakMessageHandler(context.coordinator), name: pickerMessageHandler)
        let web = WKWebView(frame: .zero, configuration: configuration)
        web.navigationDelegate = context.coordinator
        web.uiDelegate = context.coordinator
        web.isOpaque = false
        context.coordinator.load(into: web)
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {}

    static func dismantleUIView(_ web: WKWebView, coordinator: Coordinator) {
        web.configuration.userContentController.removeScriptMessageHandler(forName: pickerMessageHandler)
        web.stopLoading()
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
        /// Where the Picker's failures are recorded. Never the token.
        nonisolated private static let log = Logger(subsystem: "gh.moneytrack.app", category: "picker")

        private let request: PickerRequest
        private let onAnswer: (PickerAnswer) -> Void
        private var isOpened = false
        private var isAnswered = false
        /// Windows the Picker opened, shown over the page until they close.
        private var popups: [WKWebView] = []

        init(request: PickerRequest, onAnswer: @escaping (PickerAnswer) -> Void) {
            self.request = request
            self.onAnswer = onAnswer
        }

        func load(into web: WKWebView) {
            guard let url = Bundle.main.url(forResource: "picker", withExtension: "html") else {
                answer(.failed("picker.html is not in the app's resources"))
                return
            }
            do {
                web.loadHTMLString(try String(contentsOf: url, encoding: .utf8), baseURL: pickerBaseURL)
            } catch {
                answer(.failed("picker.html could not be read: \(error)"))
            }
        }

        private func answer(_ answer: PickerAnswer) {
            guard !isAnswered else { return }
            isAnswered = true
            if case .failed(let reason) = answer { Self.log.error("the picker failed: \(reason, privacy: .private)") }
            onAnswer(answer)
        }

        // MARK: The page

        func webView(
            _ web: WKWebView,
            decidePolicyFor navigationAction: WKNavigationAction,
            decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void
        ) {
            // No target frame is a new window, which is a page of its own.
            let isMainFrame = navigationAction.targetFrame?.isMainFrame ?? true
            guard isPickerNavigationAllowed(navigationAction.request.url, isMainFrame: isMainFrame) else {
                Self.log.error("the picker was refused a page on \(navigationAction.request.url?.host ?? "no host", privacy: .public)")
                decisionHandler(.cancel)
                return
            }
            decisionHandler(.allow)
        }

        func webView(_ web: WKWebView, didFinish navigation: WKNavigation!) {
            // Only the page itself is opened: a popup or a later navigation finishing is not it.
            guard !isOpened, !isPopup(web), web.url?.host == pickerBaseURL.host else { return }
            isOpened = true
            do {
                web.evaluateJavaScript(try request.openScript()) { [weak self] _, error in
                    if let error { self?.answer(.failed("openPicker threw: \(error.localizedDescription)")) }
                }
            } catch {
                answer(.failed("the picker's settings could not be written: \(error)"))
            }
        }

        func webView(_ web: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
            // A popup that fails to load is Google's to handle; only the page itself matters.
            guard !isPopup(web) else { return }
            answer(.failed("the picker page stopped loading: \(error.localizedDescription)"))
        }

        func webView(_ web: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
            // A popup that fails to load is Google's to handle; only the page itself matters.
            guard !isPopup(web) else { return }
            answer(.failed("the picker page did not load: \(error.localizedDescription)"))
        }

        func webViewWebContentProcessDidTerminate(_ web: WKWebView) {
            guard !isPopup(web) else { return }
            answer(.failed("the picker page's process ended"))
        }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            guard message.name == pickerMessageHandler,
                  isPickerMessageTrusted(isMainFrame: message.frameInfo.isMainFrame,
                                         originHost: message.frameInfo.securityOrigin.host),
                  !isPopup(message.webView)
            else {
                Self.log.error("the picker ignored a message from \(message.frameInfo.securityOrigin.host, privacy: .public)")
                return
            }
            answer(pickerAnswer(message.body, slotIds: request.fileIds))
        }

        // MARK: Windows the Picker opens

        private func isPopup(_ web: WKWebView?) -> Bool { popups.contains { $0 === web } }

        func webView(
            _ web: WKWebView,
            createWebViewWith configuration: WKWebViewConfiguration,
            for navigationAction: WKNavigationAction,
            windowFeatures: WKWindowFeatures
        ) -> WKWebView? {
            guard let url = navigationAction.request.url, isPickerURLAllowed(url) || url.absoluteString.isEmpty else {
                Self.log.error("the picker was refused a window on \(navigationAction.request.url?.host ?? "no host", privacy: .public)")
                return nil
            }
            // WebKit insists a popup is made with the configuration it hands over, which shares
            // the page's content controller and so its `picker` handler. A popup's messages are
            // turned away in `userContentController(_:didReceive:)` instead: they come from
            // another web view and another origin.
            let popup = WKWebView(frame: web.bounds, configuration: configuration)
            popup.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            popup.uiDelegate = self
            popup.navigationDelegate = self
            web.addSubview(popup)
            popups.append(popup)
            return popup
        }

        func webViewDidClose(_ web: WKWebView) {
            web.removeFromSuperview()
            popups.removeAll { $0 === web }
        }
    }
}

/// Hands messages to the coordinator without the content controller keeping it alive, which
/// would hold the web view and its coordinator in a cycle.
@MainActor
private final class WeakMessageHandler: NSObject, WKScriptMessageHandler {
    private weak var target: WKScriptMessageHandler?

    init(_ target: WKScriptMessageHandler) {
        self.target = target
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        target?.userContentController(controller, didReceive: message)
    }
}
