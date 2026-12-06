import MoneytrackKit
import SwiftUI

/// Spending by category: one month at a time, split by category, money in below. The month
/// moves back freely and forward as far as this one: a month not yet started has nothing to split.
struct SpendingScreen: View {
    @Environment(AppModel.self) private var model
    @State private var month = Date()
    @State private var breakdowns: [BreakdownDto]?
    @State private var currency: String?
    @State private var problem: String?

    private var calendar: Calendar { model.words.calendar }
    private var canGoLater: Bool { !calendar.isDate(month, equalTo: Date(), toGranularity: .month) }

    var body: some View {
        List {
            Section {
                HStack {
                    Button { step(-1) } label: { Image(systemName: "chevron.left") }
                        .accessibilityLabel("Previous month")
                    Spacer()
                    Text(model.words.monthYear(month)).font(.headline).foregroundStyle(Palette.ink)
                        .accessibilityAddTraits(.updatesFrequently)
                    Spacer()
                    Button { step(1) } label: { Image(systemName: "chevron.right") }
                        .disabled(!canGoLater)
                        .accessibilityLabel("Next month")
                }
                .buttonStyle(.borderless)
                .tint(Palette.action)
            }
            .listRowBackground(Palette.surface)
            FormProblem(text: problem)
            if let breakdowns {
                content(breakdowns)
            } else if problem == nil {
                Section { ProgressView().frame(maxWidth: .infinity) }.listRowBackground(Color.clear)
            }
        }
        .paperForm()
        .navigationTitle("Spending")
        .task(id: ReadKey(revision: model.revision, month: month)) { await read() }
    }

    @ViewBuilder
    private func content(_ breakdowns: [BreakdownDto]) -> some View {
        if breakdowns.isEmpty {
            Section { Text("Open an account to see your spending.").foregroundStyle(Palette.ink2) }
                .listRowBackground(Palette.surface)
        } else {
            let shown = breakdowns.first { $0.currency == currency } ?? breakdowns[0]
            if breakdowns.count > 1 {
                Section {
                    Picker("Currency", selection: Binding(get: { shown.currency }, set: { currency = $0 })) {
                        ForEach(breakdowns, id: \.currency) { Text($0.currency).tag($0.currency) }
                    }
                    .pickerStyle(.segmented)
                }
                .listRowBackground(Color.clear)
            }
            Section {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Money out").font(.subheadline.weight(.semibold)).foregroundStyle(Palette.ink2)
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(currencyMark(shown.currency)).font(.headline).foregroundStyle(Palette.ink3)
                        figure(balanceText(shown.spending.total), size: 40, relativeTo: .largeTitle).foregroundStyle(Palette.ink)
                    }
                    (Text("Money in \(balanceText(shown.income.total)) · Difference ")
                        + Text(balanceText(shown.net)).foregroundStyle(isNegative(shown.net) ? Palette.vermilion : Palette.ink2))
                        .font(.subheadline)
                        .foregroundStyle(Palette.ink2)
                }
                .accessibilityElement(children: .combine)
                .padding(.vertical, 4)
            }
            .listRowBackground(Palette.surface)
            if shown.spending.lines.isEmpty && shown.income.lines.isEmpty {
                Section {
                    Text("Nothing in \(model.words.monthYear(month)). Add entries from the ledger and they'll be split by category here.")
                        .foregroundStyle(Palette.ink2)
                }
                .listRowBackground(Palette.surface)
            }
            if !shown.spending.lines.isEmpty { side("Spending", shown.spending, fill: Palette.chartOut) }
            if !shown.income.lines.isEmpty { side("Income", shown.income, fill: Palette.chartIn) }
            Section {
                EmptyView()
            } footer: {
                Text("Moving money between your own accounts isn't counted as spending or income. Planned entries aren't counted until they happen.")
            }
        }
    }

    private func side(_ title: String, _ side: SideDto, fill: Color) -> some View {
        Section {
            ForEach(shareLines(side)) { line in
                VStack(alignment: .leading, spacing: 6) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(line.name)
                            .font(line.isPart ? .subheadline : .body)
                            .foregroundStyle(line.isUnnamed ? Palette.ink3 : Palette.ink)
                        Spacer(minLength: 8)
                        Text(line.share.label).font(.caption).foregroundStyle(Palette.ink3)
                        Text(balanceText(line.total))
                            .font((line.isPart ? Font.subheadline : .body).weight(.semibold).monospacedDigit())
                            .foregroundStyle(Palette.ink)
                    }
                    ShareBar(basisPoints: line.share.basisPoints, fill: fill, thickness: line.isPart ? 2 : 4)
                }
                .padding(.leading, line.isPart ? 16 : 0)
                .accessibilityElement(children: .combine)
            }
        } header: {
            HStack {
                Text(title)
                Spacer()
                Text(balanceText(side.total)).monospacedDigit()
            }
        }
        .listRowBackground(Palette.surface)
    }

    private func step(_ months: Int) {
        guard let next = calendar.date(byAdding: .month, value: months, to: month) else { return }
        month = min(next, Date())
    }

    private func read() async {
        guard let ledger = model.ledger else { return }
        do {
            breakdowns = try await ledger.breakdown(month: month, calendar: calendar)
            problem = nil
        } catch {
            problem = "Spending by category could not be worked out. Go back and try again."
        }
    }
}

/// Money over time: months side by side, then one picked month by day and by category. The
/// window of months always ends with this one; picking a month changes what shows below it.
struct TrendsScreen: View {
    @Environment(AppModel.self) private var model
    @State private var range = defaultTrendRange
    @State private var picked = Date()
    @State private var trends: [TrendDto]?
    @State private var daily: [DailyDto] = []
    @State private var breakdowns: [BreakdownDto] = []
    @State private var problem: String?

    private var calendar: Calendar { model.words.calendar }

    var body: some View {
        List {
            Section {
                Picker("Months", selection: $range) {
                    ForEach(trendRanges, id: \.self) { Text("\($0) months").tag($0) }
                }
                .pickerStyle(.segmented)
            }
            .listRowBackground(Color.clear)
            FormProblem(text: problem)
            if let trends {
                if trends.isEmpty {
                    Section { Text("Open an account to see charts.").foregroundStyle(Palette.ink2) }
                        .listRowBackground(Palette.surface)
                }
                ForEach(trends, id: \.currency) { trend in months(trend, isOneOfMany: trends.count > 1) }
                if !trends.isEmpty {
                    dayByDay
                    whereItWent
                }
            } else if problem == nil {
                Section { ProgressView().frame(maxWidth: .infinity) }.listRowBackground(Color.clear)
            }
        }
        .paperForm()
        .navigationTitle("Money over time")
        .task(id: ReadKey(revision: model.revision, month: picked, range: range)) { await read() }
    }

    private func months(_ trend: TrendDto, isOneOfMany: Bool) -> some View {
        Section {
            if isQuiet(trend) {
                Text("Nothing came in or went out in these months. Once you add entries, each month shows here.")
                    .foregroundStyle(Palette.ink2)
            } else {
                MonthBars(trend: trend, picked: picked, words: model.words) { picked = $0 }
                    .padding(.vertical, 6)
                if let month = trend.months.first(where: { isPicked($0) }) {
                    Text(monthFigures(month, currency: trend.currency, words: model.words))
                        .font(.subheadline).foregroundStyle(Palette.ink)
                }
                DisclosureGroup("Every month's figures") {
                    ForEach(trend.months, id: \.month) { month in
                        LabeledContent(monthName(month, model.words)) {
                            VStack(alignment: .trailing, spacing: 1) {
                                Text("In \(balanceText(month.income)) · Out \(balanceText(month.spending))")
                                Text("Difference \(balanceText(month.net))")
                                    .foregroundStyle(isNegative(month.net) ? Palette.vermilion : Palette.ink3)
                            }
                            .font(.footnote.monospacedDigit())
                        }
                    }
                }
                .tint(Palette.action)
            }
        } header: {
            Text(isOneOfMany ? "Money in and out, \(trend.currency)" : "Money in and out")
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 14) {
                    Key(color: Palette.chartIn, label: "Money in")
                    Key(color: Palette.chartOut, label: "Money out")
                }
                Text("In \(trend.currency). Tap a month to see it below.")
            }
        }
        .listRowBackground(Palette.surface)
    }

    private var dayByDay: some View {
        Section("Spending day by day in \(model.words.monthYear(picked))") {
            ForEach(daily, id: \.currency) { days in
                if let summary = dailySummary(days, words: model.words) {
                    Text(summary).font(.subheadline).foregroundStyle(Palette.ink)
                    DayBars(daily: days, words: model.words).padding(.vertical, 6)
                } else {
                    Text("Nothing spent in \(days.currency) this month.").foregroundStyle(Palette.ink2)
                }
            }
        }
        .listRowBackground(Palette.surface)
    }

    private var whereItWent: some View {
        Section("Where the money went in \(model.words.monthYear(picked))") {
            ForEach(breakdowns, id: \.currency) { breakdown in
                if breakdown.spending.lines.isEmpty {
                    Text("No spending in \(breakdown.currency) this month.").foregroundStyle(Palette.ink2)
                } else {
                    Text("\(balanceText(breakdown.spending.total)) \(breakdown.currency) in all. Each bar is that category's share.")
                        .font(.subheadline).foregroundStyle(Palette.ink2)
                    ForEach(breakdown.spending.lines, id: \.categoryId) { line in
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(line.name ?? "No category").foregroundStyle(line.categoryId == nil ? Palette.ink3 : Palette.ink)
                                Spacer()
                                Text("\(balanceText(line.total)) · \(line.share.label)").font(.body.monospacedDigit())
                            }
                            ShareBar(basisPoints: line.share.basisPoints, fill: Palette.chartOut, thickness: 10)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
            }
        }
        .listRowBackground(Palette.surface)
    }

    private func isPicked(_ month: TrendMonthDto) -> Bool {
        guard let date = model.words.month(fromIso: month.month) else { return false }
        return calendar.isDate(date, equalTo: picked, toGranularity: .month)
    }

    private func read() async {
        guard let ledger = model.ledger else { return }
        do {
            trends = try await ledger.trend(until: Date(), months: range, calendar: calendar)
            daily = try await ledger.daily(month: picked, calendar: calendar)
            breakdowns = try await ledger.breakdown(month: picked, calendar: calendar)
            problem = nil
        } catch {
            problem = "Money over time could not be worked out. Go back and try again."
        }
    }
}

/// What a screen's reads depend on: a write, the month shown, and how many months.
private struct ReadKey: Equatable {
    let revision: Int
    let month: Date
    var range = 0
}

/// A category's share of its side, as a bar across the row.
struct ShareBar: View {
    let basisPoints: UInt16
    let fill: Color
    let thickness: CGFloat

    var body: some View {
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule().fill(Palette.sunk)
                Capsule().fill(fill).frame(width: proxy.size.width * CGFloat(basisPoints) / CGFloat(fullScale))
            }
        }
        .frame(height: thickness)
        .accessibilityHidden(true)
    }
}

/// The whole of Rust's 0 to 10 000 scale for shares and bar heights.
private let fullScale = 10_000

private struct Key: View {
    let color: Color
    let label: String

    var body: some View {
        HStack(spacing: 4) {
            RoundedRectangle(cornerRadius: 2).fill(color).frame(width: 10, height: 10)
            Text(label)
        }
    }
}

/// Months side by side, money in beside money out, on the scale and gridlines Rust gives.
/// Tapping a month picks it.
private struct MonthBars: View {
    let trend: TrendDto
    let picked: Date
    let words: DateWords
    let onPick: (Date) -> Void

    private static let plot: CGFloat = 160
    private static let gutter: CGFloat = 52

    var body: some View {
        // Top-aligned, so the scale lines up with the bars and not with the month names under them.
        HStack(alignment: .top, spacing: 0) {
            Gridlines(ticks: trend.ticks, plot: Self.plot).frame(width: Self.gutter, height: Self.plot)
            HStack(alignment: .top, spacing: 4) {
                ForEach(trend.months, id: \.month) { month in
                    let date = words.month(fromIso: month.month)
                    let isPicked = date.map { words.calendar.isDate($0, equalTo: picked, toGranularity: .month) } ?? false
                    Button {
                        if let date { onPick(date) }
                    } label: {
                        VStack(spacing: 4) {
                            HStack(alignment: .bottom, spacing: 2) {
                                bar(month.incomeLevelBps, Palette.chartIn)
                                bar(month.spendingLevelBps, Palette.chartOut)
                            }
                            .frame(height: Self.plot, alignment: .bottom)
                            Text(date.map(words.monthShort) ?? "")
                                .font(.caption2.weight(isPicked ? .bold : .regular))
                                .foregroundStyle(isPicked ? Palette.ink : Palette.ink3)
                        }
                        .opacity(isPicked ? 1 : 0.55)
                        .frame(maxWidth: .infinity)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(monthSpoken(month, currency: trend.currency, words: words))
                    .accessibilityAddTraits(isPicked ? .isSelected : [])
                }
            }
        }
    }

    private func bar(_ bps: UInt16, _ color: Color) -> some View {
        UnevenRoundedRectangle(topLeadingRadius: 3, topTrailingRadius: 3)
            .fill(color)
            .frame(height: max(Self.plot * CGFloat(bps) / CGFloat(fullScale), bps > 0 ? 1 : 0))
            .frame(maxWidth: 14)
    }
}

/// One month's spending, a bar a day, on Rust's scale.
private struct DayBars: View {
    let daily: DailyDto
    let words: DateWords

    private static let plot: CGFloat = 120
    private static let gutter: CGFloat = 52

    var body: some View {
        HStack(alignment: .bottom, spacing: 0) {
            Gridlines(ticks: daily.ticks, plot: Self.plot).frame(width: Self.gutter, height: Self.plot)
            HStack(alignment: .bottom, spacing: 1) {
                ForEach(daily.days, id: \.date) { day in
                    UnevenRoundedRectangle(topLeadingRadius: 1.5, topTrailingRadius: 1.5)
                        .fill(Palette.chartOut)
                        .frame(height: max(Self.plot * CGFloat(day.levelBps) / CGFloat(fullScale), day.levelBps > 0 ? 1 : 0))
                        .frame(maxWidth: .infinity)
                }
            }
            .frame(height: Self.plot, alignment: .bottom)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(dailySummary(daily, words: words) ?? "Nothing spent")
    }
}

/// The amounts up the left of a chart, at the heights Rust set them.
private struct Gridlines: View {
    let ticks: [TickDto]
    let plot: CGFloat

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            ForEach(ticks, id: \.levelBps) { tick in
                Text(balanceText(tick.amount).replacingOccurrences(of: ".00", with: ""))
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(Palette.ink3)
                    .padding(.trailing, 6)
                    .offset(y: -plot * CGFloat(tick.levelBps) / CGFloat(fullScale) + 6)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        .accessibilityHidden(true)
    }
}
