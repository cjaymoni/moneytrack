import XCTest
@testable import MoneytrackKit

/// Reading the Google settings the build put in Info.plist.
final class GoogleSettingsTests: XCTestCase {
    private let filled: [String: Any] = [
        "GIDClientID": "123-abc.apps.googleusercontent.com",
        "GoogleProjectNumber": "123",
        "GooglePickerAPIKey": "picker-key",
    ]

    func testFilledSettingsRead() {
        let settings = GoogleSettings(info: filled)
        XCTAssertEqual(settings?.clientID, "123-abc.apps.googleusercontent.com")
        XCTAssertEqual(settings?.projectNumber, "123")
        XCTAssertEqual(settings?.pickerAPIKey, "picker-key")
    }

    func testABuildWithoutAnEnvFileHasNoSettings() {
        XCTAssertNil(GoogleSettings(info: nil))
        var empty = filled
        empty["GooglePickerAPIKey"] = ""
        XCTAssertNil(GoogleSettings(info: empty))
        var missing = filled
        missing.removeValue(forKey: "GIDClientID")
        XCTAssertNil(GoogleSettings(info: missing))
    }

    func testASettingLeftUnexpandedIsNotTakenForAValue() {
        var unexpanded = filled
        unexpanded["GoogleProjectNumber"] = "$(GOOGLE_PROJECT_NUMBER)"
        XCTAssertNil(GoogleSettings(info: unexpanded))
    }
}
