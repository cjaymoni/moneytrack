import SwiftUI

// The engraved linework of the Security Thread world, ported from `design/tokens/guilloche.js`
// and matching `Engraving.kt`. Every rosette and band is drawn, never shipped as an image, and
// all of it is decoration hidden from VoiceOver.

/// A hypotrochoid in the reference's 200-unit box: a circle of radius `rolling` rolling inside
/// one of radius `fixed`, pen at `pen`, for `turns` turns.
struct Hypotrochoid {
    let fixed: Double
    let rolling: Double
    let pen: Double
    let turns: Int

    /// The curve sampled `steps` times, centred on the origin.
    func points(steps: Int) -> [CGPoint] {
        precondition(steps > 0 && rolling > 0 && turns > 0, "a hypotrochoid needs steps, turns and a rolling circle")
        let inner = fixed - rolling
        return (0...steps).map { i in
            let t = Double(i) / Double(steps) * 2 * .pi * Double(turns)
            return CGPoint(
                x: inner * cos(t) + pen * cos(inner / rolling * t),
                y: inner * sin(t) - pen * sin(inner / rolling * t)
            )
        }
    }
}

private let rosetteLayers = [
    Hypotrochoid(fixed: 60, rolling: 21, pen: 38, turns: 7),
    Hypotrochoid(fixed: 72, rolling: 27, pen: 30, turns: 9),
    Hypotrochoid(fixed: 48, rolling: 15, pen: 34, turns: 5),
]

/// The rosette in the engraved field's corner, stroked in Engraved Mist.
struct Rosette: View {
    var body: some View {
        Canvas { context, size in
            let scale = min(size.width, size.height) / 200
            let centre = CGPoint(x: size.width / 2, y: size.height / 2)
            for (index, layer) in rosetteLayers.enumerated() {
                var path = Path()
                path.addLines(layer.points(steps: 900).map { CGPoint(x: centre.x + $0.x * scale, y: centre.y + $0.y * scale) })
                context.opacity = 0.32 * (1 - Double(index) * 0.2)
                context.stroke(path, with: .color(Palette.onNote2), lineWidth: 0.6)
            }
        }
        .accessibilityHidden(true)
    }
}

/// The six-line wave band that closes the engraved field.
struct WaveBand: View {
    var body: some View {
        Canvas { context, size in
            let unit = size.height / 22
            context.opacity = 0.7
            for line in 0..<6 {
                var path = Path()
                var x: CGFloat = 0
                while x <= size.width {
                    let u = Double(x / unit)
                    let y = 11 + sin(u / 9 + Double(line) * 0.9) * (5 + Double(line) * 0.6) * cos(u / 61)
                    let point = CGPoint(x: x, y: CGFloat(y) * unit)
                    if x == 0 { path.move(to: point) } else { path.addLine(to: point) }
                    x += 3 * unit
                }
                context.stroke(path, with: .color(Palette.onNote2), lineWidth: 0.8)
            }
        }
        .frame(height: 22)
        .accessibilityHidden(true)
    }
}

/// The engraved field: intaglio green lit from the top-left, the iris shift into plum in the
/// top-right corner, and a rosette under it.
struct EngravedField: View {
    /// How far the field reaches above the area it is meant to show, for a field drawn behind
    /// the bars and the overscroll. The engraving is anchored `barHeight` above the content so
    /// the glow and the rosette sit where the eye meets the top of the screen.
    var overhang: CGFloat = 0
    private let barHeight: CGFloat = 120

    var body: some View {
        ZStack(alignment: .top) {
            Palette.note2
            engraving.padding(.top, max(overhang - barHeight, 0))
        }
        .clipped()
        .accessibilityHidden(true)
    }

    private var engraving: some View {
        GeometryReader { proxy in
            ZStack(alignment: .topTrailing) {
                LinearGradient(
                    stops: [.init(color: Palette.note2, location: 0), .init(color: Palette.note, location: 0.55)],
                    startPoint: UnitPoint(x: 0.33, y: 0),
                    endPoint: UnitPoint(x: 0.67, y: 1)
                )
                RadialGradient(
                    colors: [Palette.iris, .clear],
                    center: .topTrailing,
                    startRadius: 0,
                    endRadius: proxy.size.width * 0.72
                )
                Rosette()
                    .frame(width: 290, height: 290)
                    .offset(x: 96, y: 44)
            }
        }
        .clipped()
    }
}

private let ringCurve = Hypotrochoid(fixed: 96, rolling: 8, pen: 14, turns: 8)

/// An engraved seal: the hypotrochoid ring with a Bodoni letter at its centre, or a filled
/// disc behind the ring for a budget's cap pin.
struct Seal: View {
    let size: CGFloat
    let color: Color
    var letter: String?
    var isPin = false

    var body: some View {
        ZStack {
            Canvas { context, canvas in
                let scale = min(canvas.width, canvas.height) / 200
                let centre = CGPoint(x: canvas.width / 2, y: canvas.height / 2)
                if isPin {
                    context.fill(Path(ellipseIn: CGRect(x: centre.x - 98 * scale, y: centre.y - 98 * scale, width: 196 * scale, height: 196 * scale)), with: .color(Palette.paper))
                }
                var ring = Path()
                ring.addLines(ringCurve.points(steps: 600).map { CGPoint(x: centre.x + $0.x * scale, y: centre.y + $0.y * scale) })
                context.stroke(ring, with: .color(color), lineWidth: (isPin ? 8 : 6) * scale)
            }
            if let letter {
                Text(letter)
                    .font(Figures.font(size: size * 0.42, relativeTo: .body))
                    .foregroundStyle(color)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

/// Engraved hatching across a rect, lines at `degrees` from the x axis, `gap` apart.
func hatch(_ context: inout GraphicsContext, in rect: CGRect, color: Color, degrees: Double, gap: CGFloat = 4) {
    guard rect.width > 0, rect.height > 0 else { return }
    let run = rect.height / CGFloat(tan(degrees * .pi / 180))
    var path = Path()
    var x = rect.minX - abs(run) - gap
    while x < rect.maxX + abs(run) {
        path.move(to: CGPoint(x: x, y: rect.maxY))
        path.addLine(to: CGPoint(x: x + run, y: rect.minY))
        x += gap
    }
    var clipped = context
    clipped.clip(to: Path(rect))
    clipped.stroke(path, with: .color(color), lineWidth: 1.2)
}
