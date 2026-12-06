import SwiftUI

/// The fills the design gives controls inside a sheet, where glass would sit on glass.
enum SheetFill {
    /// Plain buttons inside a sheet: a quiet grey that works on either scheme.
    static let quiet = Color(light: Color(red: 118 / 255, green: 128 / 255, blue: 120 / 255).opacity(0.16),
                             dark: Color(red: 150 / 255, green: 165 / 255, blue: 155 / 255).opacity(0.18))
}

extension Color {
    /// A colour that follows the light or dark scheme.
    init(light: Color, dark: Color) {
        self.init(UIColor { $0.userInterfaceStyle == .dark ? UIColor(dark) : UIColor(light) })
    }
}

/// A sheet's top bar: the title centred, a quiet circle on one side and, optionally, the one
/// tinted circle on the other, as iOS 26 sheets draw them.
struct SheetBar: View {
    let title: String
    var leading: SheetButton?
    var trailing: SheetButton?

    var body: some View {
        ZStack {
            Text(title).font(.headline).foregroundStyle(Palette.ink).accessibilityAddTraits(.isHeader)
            HStack {
                if let leading { leading }
                Spacer()
                if let trailing { trailing }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .frame(minHeight: 60)
    }
}

/// A 44-point circle in a sheet's bar: quiet for Close and Cancel, tinted for Save.
struct SheetButton: View {
    enum Kind { case close, save }
    let kind: Kind
    let label: String
    var isEnabled = true
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: kind == .close ? "xmark" : "checkmark")
                .font(.system(size: 17, weight: .semibold))
                .frame(width: 44, height: 44)
                .foregroundStyle(kind == .save && isEnabled ? Palette.onAction : (isEnabled ? Palette.ink : Palette.ink3))
                .background(kind == .save && isEnabled ? Palette.action : (kind == .save ? Palette.sunk : SheetFill.quiet), in: Circle())
        }
        .buttonStyle(.plain)
        .disabled(!isEnabled)
        .accessibilityLabel(label)
    }
}

/// A full-width pill in a sheet's footer: quiet, or the one tinted action.
struct SheetPill: View {
    let title: String
    var systemImage: String?
    var isProminent = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                if let systemImage { Image(systemName: systemImage).font(.system(size: 17, weight: .bold)) }
                Text(title).font(.system(size: 17, weight: .semibold))
            }
            .frame(maxWidth: .infinity, minHeight: 50)
            .foregroundStyle(isProminent ? Palette.onAction : Palette.ink)
            .background(isProminent ? Palette.action : SheetFill.quiet, in: Capsule())
        }
        .buttonStyle(.plain)
    }
}

extension View {
    /// A sheet's glass, tinted toward the paper so it reads as part of the same world rather
    /// than the system's neutral grey.
    func paperSheetBackground() -> some View {
        presentationBackground {
            ZStack {
                Rectangle().fill(.regularMaterial)
                Palette.paper.opacity(0.72)
            }
        }
    }
}
