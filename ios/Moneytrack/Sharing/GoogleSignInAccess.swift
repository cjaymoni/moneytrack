import GoogleSignIn
import MoneytrackKit
import os
import UIKit

/// Drive access tokens from Google Sign-In, for the `drive.file` scope only.
///
/// Google Sign-In reads the client from `GIDClientID` in Info.plist (`ios/Config/Info.plist`)
/// and returns through the reversed-client URL scheme, which the app hands back in
/// `onOpenURL`. Tokens live in Google Sign-In's own Keychain entry; this keeps none.
@MainActor
final class GoogleSignInAccess: GoogleAccess {
    /// Where sign-in failures are recorded for whoever debugs them. Never a token.
    nonisolated private static let log = Logger(subsystem: "gh.moneytrack.app", category: "google")

    /// Brings back the last sign-in without showing anything, so the first automatic sync of
    /// this launch has a user. Having none is not a failure: the person signs in when asked.
    func restore() async {
        let signIn = GIDSignIn.sharedInstance
        guard signIn.currentUser == nil, signIn.hasPreviousSignIn() else { return }
        do {
            _ = try await signIn.restorePreviousSignIn()
        } catch {
            Self.log.notice("restore the previous Google sign-in failed: \(String(describing: error), privacy: .private)")
        }
    }

    /// Signs out of Google on this phone, as erasing everything does.
    func signOut() {
        GIDSignIn.sharedInstance.signOut()
    }

    func accessToken(interactive: Bool, isRefused: Bool) async throws -> String {
        if isRefused {
            // Google may still think the refused token good (access revoked before it
            // expired), so neither it nor a refresh of it will do: sign in afresh.
            guard interactive else { throw GoogleAccessError.needsSignIn }
            GIDSignIn.sharedInstance.signOut()
            return try await signIn(fresh: true).accessToken.tokenString
        }
        let user = try await signedInUser(interactive: interactive)
        do {
            return try await user.refreshTokensIfNeeded().accessToken.tokenString
        } catch {
            let mapped = Self.mapped(error, while: .refreshing)
            // A refresh Google refused (revoked, expired) needs the person; with them here,
            // signing in again is the way through.
            guard interactive, mapped == .needsSignIn else { throw mapped }
            return try await signIn(fresh: true).accessToken.tokenString
        }
    }

    /// The signed-in user holding the Drive scope, signing in or asking for the scope only when
    /// `interactive`.
    private func signedInUser(interactive: Bool) async throws -> GIDGoogleUser {
        await restore()
        if let user = GIDSignIn.sharedInstance.currentUser, Self.hasDriveScope(user) { return user }
        guard interactive else { throw GoogleAccessError.needsSignIn }
        return try await signIn(fresh: false)
    }

    /// Shows Google's sign-in, or asks a signed-in user for the Drive scope, and checks it was
    /// granted: the consent screen lets the person untick it.
    private func signIn(fresh: Bool) async throws -> GIDGoogleUser {
        let presenter = try Self.presenter()
        let signIn = GIDSignIn.sharedInstance
        let result: GIDSignInResult
        do {
            if !fresh, let user = signIn.currentUser {
                result = try await user.addScopes([driveFileScope], presenting: presenter)
            } else {
                result = try await signIn.signIn(withPresenting: presenter, hint: nil, additionalScopes: [driveFileScope])
            }
        } catch {
            throw Self.mapped(error, while: .signingIn)
        }
        guard Self.hasDriveScope(result.user) else { throw GoogleAccessError.scopeDeclined }
        return result.user
    }

    private static func hasDriveScope(_ user: GIDGoogleUser) -> Bool {
        user.grantedScopes?.contains(driveFileScope) == true
    }

    /// The view controller on top, which Google's sign-in is presented over.
    private static func presenter() throws -> UIViewController {
        let window = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .first(where: \.isKeyWindow)
        guard var top = window?.rootViewController else {
            throw GoogleAccessError.failed("no window to show Google's sign-in over")
        }
        while let presented = top.presentedViewController, !presented.isBeingDismissed { top = presented }
        return top
    }

    /// Google Sign-In's errors as the app acts on them (`GoogleSignInErrors.mapped`), logged
    /// with the error but never a token.
    private static func mapped(_ error: Error, while step: GoogleSignInErrors.Step) -> GoogleAccessError {
        let nsError = error as NSError
        log.error("Google sign-in failed: \(nsError.domain, privacy: .public) \(nsError.code, privacy: .public) \(String(describing: error), privacy: .private)")
        return GoogleSignInErrors.mapped(error, while: step)
    }
}
