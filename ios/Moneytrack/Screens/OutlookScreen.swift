import MoneytrackKit
import SwiftUI

/// Where the balance is heading, as the design draws it: the lowest point in Bodoni, a
/// sentence saying when, the engraved walk on one scale above and below zero, then the planned
/// rows that move it.
struct OutlookScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Text("Outlook")
                        .font(.system(size: 34, weight: .bold))
                        .tracking(-0.34)
                        .foregroundStyle(Palette.ink)
                        .padding(.horizontal, 20)
                        .padding(.top, 8)
                        .accessibilityAddTraits(.isHeader)
                    if let walk = model.walk {
                        low(walk).padding(.horizontal, 20).padding(.top, 16)
                        WalkChart(walk: walk, words: model.words)
                            .frame(height: 180)
                            .padding(.horizontal, 20)
                            .padding(.top, 14)
                        whatIfs.padding(.top, 22)
                        planned.padding(.top, 22)
                    } else {
                        Text("Open an account to see where its balance is heading.")
                            .font(.body)
                            .foregroundStyle(Palette.ink2)
                            .padding(20)
                    }
                }
                .padding(.bottom, 140)
            }
            .background(Palette.paper)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { rangeMenu } }
            .toolbarBackground(.hidden, for: .navigationBar)
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private var rangeMenu: some View {
        Menu {
            Picker("Look ahead", selection: Binding(get: { model.outlookDays }, set: { model.outlookDays = $0 })) {
                ForEach(outlookRanges, id: \.self) { days in
                    Text("\(days) days, \(outlookRangeLabel(days: days, from: Date(), words: model.words).lowercased())").tag(days)
                }
            }
        } label: {
            HStack(spacing: 4) {
                Text(outlookRangeLabel(days: model.outlookDays, from: Date(), words: model.words))
                    .font(.system(size: 15, weight: .semibold))
                Image(systemName: "chevron.down").font(.system(size: 13, weight: .bold))
            }
        }
        .accessibilityLabel("Looking ahead \(model.outlookDays) days. Change")
    }

    private func low(_ walk: OutlookWalk) -> some View {
        let lowest = walk.low.balance
        let text = balanceText(MoneyDto(minorUnits: lowest, currency: walk.currency))
        let sentence = lowSentence(walk, words: model.words)
        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text(currencyMark(walk.currency))
                    .font(.system(size: 18, weight: .bold))
                    .tracking(0.7)
                    .foregroundStyle(Palette.ink3)
                figure(text, size: 54, relativeTo: .largeTitle)
                    .foregroundStyle(lowest < 0 ? Palette.vermilion : Palette.ink)
                    .minimumScaleFactor(0.5)
                    .lineLimit(1)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Lowest point \(text) \(walk.currency)")
            (Text(sentence.lead) + Text(sentence.bold).bold().foregroundColor(Palette.ink) + Text(sentence.tail))
                .font(.system(size: 14.5))
                .foregroundStyle(Palette.ink2)
                .frame(maxWidth: 300, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// The what-if switches, as an inset grouped list. They change only the walk above.
    @ViewBuilder
    private var whatIfs: some View {
        if !model.whatIfs.isEmpty {
            VStack(spacing: 0) {
                ForEach(Array(model.whatIfs.enumerated()), id: \.element.id) { index, line in
                    whatIfRow(line, isFirst: index == 0)
                }
            }
            .background(Palette.surface, in: RoundedRectangle(cornerRadius: 26))
            .padding(.horizontal, 16)
            Text("What-ifs only change this view. Nothing in your ledger moves.")
                .font(.system(size: 13))
                .foregroundStyle(Palette.ink3)
                .padding(.horizontal, 36)
                .padding(.top, 8)
        }
    }

    private func whatIfRow(_ line: WhatIfLine, isFirst: Bool) -> some View {
        Toggle(isOn: Binding(get: { model.whatIfsOn.contains(line.id) },
                             set: { model.setWhatIf(line.id, isOn: $0) })) {
            VStack(alignment: .leading, spacing: 1) {
                Text(line.title).font(.system(size: 16, weight: .medium)).foregroundStyle(Palette.ink)
                Text(line.sub).font(.system(size: 13.5)).foregroundStyle(Palette.ink3)
            }
        }
        // Primary in the dark scheme, where note green sinks into the paper.
        .tint(scheme == .dark ? Palette.income : Palette.note)
        .padding(.leading, 20)
        .padding(.trailing, 16)
        .padding(.vertical, 12)
        .frame(minHeight: 64)
        .overlay(alignment: .top) {
            if !isFirst { Rectangle().fill(Palette.rule).frame(height: 1).padding(.leading, 20) }
        }
        .accessibilityLabel(line.title)
        .accessibilityHint(line.sub)
    }

    /// The planned rows inside the range, as an inset grouped list.
    @ViewBuilder
    private var planned: some View {
        if model.plannedAhead.isEmpty {
            Text("Nothing planned in this range. Repeating payments you set up show here.")
                .font(.system(size: 13))
                .foregroundStyle(Palette.ink3)
                .padding(.horizontal, 36)
        } else {
            VStack(spacing: 0) {
                ForEach(Array(model.plannedAhead.enumerated()), id: \.element.transaction.id) { index, point in
                    plannedRow(point, isFirst: index == 0)
                }
            }
            .background(Palette.surface, in: RoundedRectangle(cornerRadius: 26))
            .padding(.horizontal, 16)
            Text("Planned rows from your ledger. Each moves the line above on its day.")
                .font(.system(size: 13))
                .foregroundStyle(Palette.ink3)
                .padding(.horizontal, 36)
                .padding(.top, 8)
        }
    }

    private func plannedRow(_ point: OutlookPointDto, isFirst: Bool) -> some View {
        let tx = point.transaction
        let isShort = isNegative(point.balanceAfter)
        return HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 1) {
                Text(tx.label).font(.system(size: 16, weight: .medium)).foregroundStyle(Palette.ink).lineLimit(1)
                Text([model.words.short(instant(tx.bookedAt)), model.accountName(tx.accountId)].compactMap { $0 }.joined(separator: " · "))
                    .font(.system(size: 13.5))
                    .foregroundStyle(isShort ? Palette.vermilion : Palette.ink3)
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
            Text(signedText(tx.amount, tx.direction))
                .font(.system(size: 16, weight: .bold))
                .monospacedDigit()
                .foregroundStyle(tx.direction == .in ? Palette.income : Palette.ink)
        }
        .padding(.leading, 20)
        .padding(.trailing, 16)
        .padding(.vertical, 12)
        .frame(minHeight: 64)
        .overlay(alignment: .top) {
            if !isFirst { Rectangle().fill(Palette.rule).frame(height: 1).padding(.leading, 20) }
        }
        .accessibilityElement(children: .combine)
    }
}

/// The engraved walk: a stepped line on one scale above and below zero, note hatching above a
/// double zero rule and vermilion cross-hatch below it, a seal at the lowest point with a
/// dotted drop to its day, and the days along the foot.
private struct WalkChart: View {
    let walk: OutlookWalk
    let words: DateWords
    @Environment(\.colorScheme) private var scheme

    /// The plot's top and bottom inside the frame; the foot below holds the day labels.
    private let plotTop: CGFloat = 10
    private let plotBottom: CGFloat = 150
    /// The gap between hatch lines, opened up from the design's 4 to read as engraving.
    private let hatchGap: CGFloat = 10
    /// Room the foot's "Today" and end-date labels take at each edge.
    private let edgeLabelRoom: CGFloat = 64

    var body: some View {
        Canvas { context, size in
            let scale = WalkScale(walk)
            let from = walk.from.timeIntervalSince1970
            let span = max(walk.until.timeIntervalSince1970 - from, 1)
            func x(_ date: Date) -> CGFloat { CGFloat(min(max((date.timeIntervalSince1970 - from) / span, 0), 1)) * size.width }
            func y(_ balance: Int64) -> CGFloat { plotTop + CGFloat(scale.depth(balance)) * (plotBottom - plotTop) }
            let zero = y(0)

            var line = Path()
            var level = y(walk.start)
            line.move(to: CGPoint(x: 0, y: level))
            for step in walk.steps {
                let at = x(step.at)
                line.addLine(to: CGPoint(x: at, y: level))
                level = y(step.balance)
                line.addLine(to: CGPoint(x: at, y: level))
            }
            line.addLine(to: CGPoint(x: size.width, y: level))
            var area = line
            area.addLine(to: CGPoint(x: size.width, y: zero))
            area.addLine(to: CGPoint(x: 0, y: zero))
            area.closeSubpath()

            let above = CGRect(x: 0, y: 0, width: size.width, height: zero)
            let below = CGRect(x: 0, y: zero, width: size.width, height: size.height - zero)
            var hatched = context
            hatched.clip(to: area)
            var up = hatched
            up.opacity = 0.55
            // Primary, not note: note green vanishes on the dark scheme's paper.
            hatch(&up, in: above, color: scheme == .dark ? Palette.income : Palette.note, degrees: 115, gap: hatchGap)
            hatch(&hatched, in: below, color: Palette.vermilion, degrees: 120, gap: hatchGap)
            hatch(&hatched, in: below, color: Palette.vermilion, degrees: 30, gap: hatchGap)

            context.stroke(Path { $0.move(to: CGPoint(x: 0, y: zero)); $0.addLine(to: CGPoint(x: size.width, y: zero)) },
                           with: .color(Palette.ink), lineWidth: 1)
            context.stroke(Path { $0.move(to: CGPoint(x: 0, y: zero + 3)); $0.addLine(to: CGPoint(x: size.width, y: zero + 3)) },
                           with: .color(Palette.ink), lineWidth: 0.5)

            var inkLine = context
            inkLine.clip(to: Path(above))
            inkLine.stroke(line, with: .color(Palette.ink), style: StrokeStyle(lineWidth: 2.2, lineJoin: .round))
            var redLine = context
            redLine.clip(to: Path(below))
            redLine.stroke(line, with: .color(Palette.vermilion), style: StrokeStyle(lineWidth: 2.6, lineJoin: .round))

            let low = walk.low
            let lowPoint = CGPoint(x: low.step.map { x($0.at) } ?? 0, y: y(low.balance))
            context.stroke(Path { $0.move(to: CGPoint(x: lowPoint.x, y: lowPoint.y + 8)); $0.addLine(to: CGPoint(x: lowPoint.x, y: plotBottom + 10)) },
                           with: .color(Palette.ink2), style: StrokeStyle(lineWidth: 1, dash: [2, 3]))

            let zeroLabel = context.resolve(Text("zero").font(.system(size: 11.5, weight: .bold)).foregroundColor(Palette.ink3))
            context.draw(zeroLabel, at: CGPoint(x: size.width, y: zero - 7), anchor: .bottomTrailing)

            let foot = plotBottom + 24
            func label(_ text: String, _ color: Color) -> GraphicsContext.ResolvedText {
                context.resolve(Text(text).font(.system(size: 11.5, weight: .bold)).foregroundColor(color))
            }
            context.draw(label("Today", Palette.ink3), at: CGPoint(x: 0, y: foot), anchor: .leading)
            context.draw(label(words.short(walk.until), Palette.ink3), at: CGPoint(x: size.width, y: foot), anchor: .trailing)
            // The low's day goes under its drop, unless it would sit on the "Today" or end label.
            if let step = low.step, lowPoint.x > edgeLabelRoom, lowPoint.x < size.width - edgeLabelRoom {
                context.draw(label(words.short(step.at), Palette.ink), at: CGPoint(x: lowPoint.x, y: foot), anchor: .center)
            }
        }
        .overlay(alignment: .topLeading) {
            GeometryReader { proxy in
                let point = lowPoint(in: proxy.size)
                Seal(size: 15, color: walk.low.balance < 0 ? Palette.vermilion : Palette.ink, isPin: true)
                    .position(point)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Projected balance from today to \(words.short(walk.until))")
    }

    private func lowPoint(in size: CGSize) -> CGPoint {
        let scale = WalkScale(walk)
        let from = walk.from.timeIntervalSince1970
        let span = max(walk.until.timeIntervalSince1970 - from, 1)
        let low = walk.low
        let x = low.step.map { CGFloat(min(max(($0.at.timeIntervalSince1970 - from) / span, 0), 1)) * size.width } ?? 0
        return CGPoint(x: x, y: plotTop + CGFloat(scale.depth(low.balance)) * (plotBottom - plotTop))
    }
}
