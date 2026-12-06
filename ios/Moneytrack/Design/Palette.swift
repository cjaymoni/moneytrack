import SwiftUI
import UIKit

/// The Security Thread palette, one value per appearance, as `DESIGN.md` writes it.
///
/// Every name is the token of the same name in `design/tokens/tokens.css` (`--mt-ink-2` is
/// ``ink2``), and matches `Palette.kt` on Android. Each text pairing was measured there at
/// 4.5:1 or better: change the token, then this, never a value here alone.
enum Palette {
    /// Security paper: the page.
    static let paper = dynamic(light: 0xE8EFE8, dark: 0x0B1511)
    /// Raised paper: opaque fallback for glass.
    static let surface = dynamic(light: 0xF5F8F4, dark: 0x121F19)
    /// Recessed paper: empty tracks, pressed and disabled states.
    static let sunk = dynamic(light: 0xD9E3DA, dark: 0x1A2A23)
    static let ink = dynamic(light: 0x0A1D16, dark: 0xE9F0EA)
    /// Secondary text.
    static let ink2 = dynamic(light: 0x2C463B, dark: 0xB7C7BD)
    /// The quietest text: captions, the currency mark, the by-hand proof.
    static let ink3 = dynamic(light: 0x486156, dark: 0x8FA397)
    /// Planned rows: a colour of its own, never a faded ink.
    static let inkFuture = dynamic(light: 0x465C52, dark: 0x95A89C)
    static let rule = dynamic(light: 0xC5D3C8, dark: 0x22342B)
    /// Control strokes; clears 3:1 against paper.
    static let ruleStrong = dynamic(light: 0x74897B, dark: 0x5A7064)
    /// Intaglio green: the engraved field and the primary action in light.
    static let note = dynamic(light: 0x0E4A38, dark: 0x0D3A2C)
    /// The engraved field's lit corner.
    static let note2 = dynamic(light: 0x13604A, dark: 0x155642)
    static let onNote = dynamic(light: 0xF2F6EE, dark: 0xF2F6EE)
    /// Secondary text and guilloche on the field.
    static let onNote2 = dynamic(light: 0xC4D9CC, dark: 0xA9C6B5)
    /// Money in, always with a plus; the primary action in dark.
    static let income = dynamic(light: 0x0E6A43, dark: 0x5CD39A)
    /// Awaiting your check, and the even-pace tick. Nothing else.
    static let plum = dynamic(light: 0x5A2770, dark: 0xD2A6E4)
    static let plumWash = dynamic(light: 0xECE2F0, dark: 0x251A2C)
    static let plumEdge = dynamic(light: 0x9D78AE, dark: 0x7E5A92)
    /// The plum shift in the field's corner. Graphic only.
    static let iris = dynamic(light: 0x383757, dark: 0x3A1F48)
    /// The security thread. Graphic only, never text.
    static let gold = dynamic(light: 0xB88A2A, dark: 0xC99A38)
    /// The thread's highlight edge.
    static let goldHi = dynamic(light: 0xE2BC5E, dark: 0xEBC873)
    /// The "Checked" proof word.
    static let goldText = dynamic(light: 0x775310, dark: 0xE3BF6A)
    /// Below zero, past a cap, an error.
    static let vermilion = dynamic(light: 0xB0301B, dark: 0xFF7A5E)
    /// Chart marks only.
    static let chartIn = dynamic(light: 0x0E6A43, dark: 0x5CD39A)
    /// Chart marks only: spending is slate, not an error.
    static let chartOut = dynamic(light: 0x5E6F8C, dark: 0x9AABC8)

    /// The one primary action's fill: note green in light, money-in green in dark, where a
    /// dark-green button on dark-green paper would vanish. DESIGN.md's `button-note`.
    static let action = dynamic(light: 0x0E4A38, dark: 0x5CD39A)
    /// Text on ``action``: paper in light, near-black (`on-income-dark`) in dark.
    static let onAction = dynamic(light: 0xF2F6EE, dark: 0x04140D)

    private static func dynamic(light: UInt32, dark: UInt32) -> Color {
        Color(UIColor { traits in
            rgb(traits.userInterfaceStyle == .dark ? dark : light)
        })
    }

    private static func rgb(_ hex: UInt32) -> UIColor {
        UIColor(
            red: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1
        )
    }
}
