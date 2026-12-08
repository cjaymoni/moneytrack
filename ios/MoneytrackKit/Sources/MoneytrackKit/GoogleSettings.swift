import Foundation

/// The Google sign-in and Picker settings the build put in the app's Info.plist, from the
/// repository's `.env` (`docs/google-setup.md`). None of them is secret: Google ties the
/// client to this app's bundle id, and the Picker key to the project.
public struct GoogleSettings: Equatable, Sendable {
    /// The iOS OAuth client, as Google Sign-In reads it.
    public let clientID: String
    /// The Cloud project's number, which the Picker takes as its app id.
    public let projectNumber: String
    /// The key the Picker is opened with.
    public let pickerAPIKey: String

    /// The Info.plist keys, as `ios/Config/Info.plist` writes them.
    enum Key {
        static let clientID = "GIDClientID"
        static let projectNumber = "GoogleProjectNumber"
        static let pickerAPIKey = "GooglePickerAPIKey"
    }

    /// The settings in `info`, normally `Bundle.main.infoDictionary`; `nil` when any is
    /// missing or empty, as in a build without a `.env`, so the app can say sharing is not
    /// set up rather than send Google an empty client.
    public init?(info: [String: Any]?) {
        guard
            let clientID = Self.value(info, Key.clientID),
            let projectNumber = Self.value(info, Key.projectNumber),
            let pickerAPIKey = Self.value(info, Key.pickerAPIKey)
        else { return nil }
        self.clientID = clientID
        self.projectNumber = projectNumber
        self.pickerAPIKey = pickerAPIKey
    }

    /// A value that is there, filled in, and not a build setting left unexpanded.
    private static func value(_ info: [String: Any]?, _ key: String) -> String? {
        guard let text = (info?[key] as? String)?.trimmingCharacters(in: .whitespaces),
              !text.isEmpty, !text.hasPrefix("$(")
        else { return nil }
        return text
    }
}
