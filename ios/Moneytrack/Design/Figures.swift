import CoreText
import MoneytrackKit
import SwiftUI
import UIKit

/// Bodoni Moda for big figures, and only figures (DESIGN.md's Figures Only rule). Every word
/// stays in SF Pro through the system text styles.
enum Figures {
    /// The bundled file's PostScript family name.
    private static let family = "Bodoni Moda"

    /// The optical size that keeps Bodoni's hairlines in sunlight: the Low-Contrast Cut.
    private static let lowContrastOpticalSize: CGFloat = 11

    /// `'opsz'` and `'wght'` as the four-byte axis tags Core Text keys variations by.
    private static let opticalSizeAxis = 0x6F70_737A
    private static let weightAxis = 0x7767_6874

    /// Registers the bundled Bodoni Moda for this process. Call once at launch, before any
    /// figure is drawn. A missing or unreadable file is a build fault: it is reported and the
    /// figures fall back to the system's serif rather than stopping the app.
    static func register() {
        guard let url = Bundle.main.url(forResource: "BodoniModa", withExtension: "ttf") else {
            assertionFailure("BodoniModa.ttf is not in the app bundle")
            return
        }
        var failure: Unmanaged<CFError>?
        if !CTFontManagerRegisterFontsForURL(url as CFURL, .process, &failure) {
            let reason = failure?.takeRetainedValue().localizedDescription ?? "no reason given"
            assertionFailure("Bodoni Moda could not be registered: \(reason)")
        }
    }

    /// Bodoni at [size] points and weight 800, pinned to the low-contrast cut, scaled with
    /// Dynamic Type relative to [style].
    static func font(size: CGFloat, relativeTo style: UIFont.TextStyle) -> Font {
        let descriptor = UIFontDescriptor(fontAttributes: [
            .family: family,
            kCTFontVariationAttribute as UIFontDescriptor.AttributeName: [
                opticalSizeAxis: lowContrastOpticalSize,
                weightAxis: 800,
            ],
            .featureSettings: [[
                UIFontDescriptor.FeatureKey.type: kNumberSpacingType,
                UIFontDescriptor.FeatureKey.selector: kMonospacedNumbersSelector,
            ]],
        ])
        let base = UIFont(descriptor: descriptor, size: size)
        return Font(UIFontMetrics(forTextStyle: style).scaledFont(for: base))
    }
}

/// [figure] with a leading sign set in SF Pro: DESIGN.md's Grotesque Minus rule, because
/// Bodoni's minus is a hairline. A hyphen prints as the true minus sign.
func signedFigure(_ figure: String, font: Font) -> Text {
    guard let first = figure.first, "−+-".contains(first) else {
        return Text(figure).font(font)
    }
    let sign = first == "-" ? "−" : String(first)
    return Text(sign).font(.system(.largeTitle, weight: .heavy)) + Text(figure.dropFirst()).font(font)
}

/// A figure set as the design sets it: the sign in the interface face, the whole units in
/// Bodoni at [size], the pesewas at a little over half that, so `2,418.60` reads by its cedis.
func figure(_ text: String, size: CGFloat, relativeTo style: UIFont.TextStyle) -> Text {
    let parts = figureParts(text)
    let whole = Text(parts.whole).font(Figures.font(size: size, relativeTo: style))
    let decimals = Text(parts.decimals).font(Figures.font(size: (size * 0.53).rounded(), relativeTo: style))
    guard parts.isNegative else { return whole + decimals }
    let sign = Text(minusSign).font(.system(size: size * 0.8, weight: .heavy))
    return sign + whole + decimals
}
