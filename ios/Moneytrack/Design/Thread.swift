import MoneytrackKit
import SwiftUI

/// The thread lane's centre and where row text starts, as on Android.
enum Lane {
    static let threadX: CGFloat = 26
    static let waitingX: CGFloat = 14
    static let textX: CGFloat = 52
}

/// Gold windows down the lane, 5 wide, 9 on and 6 off, grown in seven steps by `progress`.
/// A shape, so animating `progress` redraws it.
private struct Windows: Shape {
    var progress: Double
    var width: CGFloat = 5
    var animatableData: Double {
        get { progress }
        set { progress = newValue }
    }

    func path(in rect: CGRect) -> Path {
        let shown = rect.height * wovenFraction(progress)
        var path = Path()
        var top: CGFloat = 0
        while top < shown {
            path.addRect(CGRect(x: Lane.threadX - 2.5, y: top, width: width, height: min(9, shown - top)))
            top += 15
        }
        return path
    }
}

/// Dashes at `x`: planned dots or the waiting stub.
struct Dashes: Shape {
    let x: CGFloat
    let on: CGFloat
    let off: CGFloat

    func path(in rect: CGRect) -> Path {
        var path = Path()
        var top: CGFloat = 0
        while top < rect.height {
            path.addRect(CGRect(x: x - 1, y: top, width: 2, height: min(on, rect.height - top)))
            top += on + off
        }
        return path
    }
}

/// What runs down a row's thread lane: DESIGN.md's signature. Drawn behind the row.
struct ThreadLane: View {
    let mark: ThreadMark
    var progress: Double = 1

    var body: some View {
        switch mark {
        case .checked:
            ZStack(alignment: .topLeading) {
                Windows(progress: progress).fill(Palette.gold)
                Windows(progress: progress, width: 1.5).fill(Palette.goldHi)
            }
        case .byHand:
            Rectangle().fill(Palette.ink2).frame(width: 2).offset(x: Lane.threadX - 1)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        case .planned:
            Dashes(x: Lane.threadX, on: 2, off: 4).fill(Palette.ruleStrong)
        case .waiting:
            Dashes(x: Lane.waitingX, on: 3, off: 4).fill(Palette.plumEdge)
        case .none:
            EmptyView()
        }
    }
}
