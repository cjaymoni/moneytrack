import MoneytrackKit
import SwiftUI

/// Budgets, led by what is left: the field adds up the month, then each budget, worst first,
/// with its engraved meter.
struct BudgetsScreen: View {
    @Environment(AppModel.self) private var model
    @State private var isAdding = false
    /// The budget whose change sheet is open.
    @State private var editing: BudgetViewDto?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    field
                    if model.budgetList.isEmpty {
                        Text("No budgets yet. Set a limit for all your spending, or for one category, with +.")
                            .font(.body)
                            .foregroundStyle(Palette.ink2)
                            .padding(20)
                    } else {
                        key
                        ForEach(Array(model.budgetList.enumerated()), id: \.element.id) { index, card in
                            BudgetRow(card: card, isFirst: index == 0)
                                .contentShape(Rectangle())
                                .onTapGesture { editing = model.budgetViews.first { $0.budget.id == card.id } }
                                .accessibilityAddTraits(.isButton)
                                .accessibilityHint("Change or remove this budget")
                        }
                        Text("Caps are per currency. A budget in another currency counts on its own.")
                            .font(.system(size: 13))
                            .foregroundStyle(Palette.ink3)
                            .padding(.horizontal, 20)
                            .padding(.top, 8)
                    }
                }
                .padding(.bottom, 140)
            }
            .background(Palette.paper)
            .sheet(isPresented: $isAdding) { BudgetSheet(editing: nil) }
            .opensAtLaunch("budget", $isAdding)
            .sheet(item: $editing) { view in BudgetSheet(editing: view) }
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { isAdding = true } label: { Image(systemName: "plus") }
                        .foregroundStyle(Palette.onNote)
                        .accessibilityLabel("New budget")
                }
                if let summary = model.budgetSummary {
                    ToolbarItem(placement: .topBarTrailing) {
                        Menu {
                            Picker("Period", selection: .constant(summary.period)) {
                                Text(summary.period).tag(summary.period)
                            }
                        } label: {
                            HStack(spacing: 4) {
                                Text(summary.period).font(.system(size: 15, weight: .semibold))
                                Image(systemName: "chevron.down").font(.system(size: 13, weight: .bold))
                            }
                            .foregroundStyle(Palette.onNote)
                        }
                        .accessibilityLabel("Showing \(summary.period)")
                    }
                }
            }
            .toolbarColorScheme(.dark, for: .navigationBar)
            .toolbarBackground(.hidden, for: .navigationBar)
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private var field: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Budgets")
                .font(.system(size: 34, weight: .bold))
                .tracking(-0.34)
                .foregroundStyle(Palette.onNote)
                .accessibilityAddTraits(.isHeader)
            if let summary = model.budgetSummary {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(currencyMark(summary.currency))
                        .font(.system(size: 18, weight: .bold))
                        .tracking(0.7)
                        .foregroundStyle(Palette.onNote2)
                    figure(summary.left, size: 60, relativeTo: .largeTitle)
                        .foregroundStyle(Palette.onNote)
                        .lineLimit(1)
                        .layoutPriority(1)
                    Text("left of \(summary.cap)")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(Palette.onNote2)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
                .padding(.top, 4)
                .accessibilityElement(children: .combine)
                Text(summary.meta)
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(Palette.onNote2)
                    .padding(.top, 10)
            }
            WaveBand()
                .frame(height: 22)
                .padding(.horizontal, -20)
                .padding(.top, 10)
        }
        .padding(.horizontal, 20)
        .padding(.top, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(alignment: .bottom) {
            EngravedField(overhang: 600).padding(.top, -600)
        }
    }

    /// What the seal and the plum tick mean, once, above the list.
    private var key: some View {
        HStack(spacing: 16) {
            HStack(spacing: 6) {
                Seal(size: 16, color: Palette.ink, isPin: true)
                Text("Cap")
            }
            HStack(spacing: 6) {
                Rectangle().fill(Palette.plum).frame(width: 2, height: 14)
                Text("Even pace for today")
            }
        }
        .font(.system(size: 12.5, weight: .semibold))
        .foregroundStyle(Palette.ink3)
        .padding(.horizontal, 20)
        .padding(.top, 14)
        .accessibilityHidden(true)
    }
}

private struct BudgetRow: View {
    let card: BudgetCard
    let isFirst: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(card.name).font(.system(size: 16, weight: .bold)).foregroundStyle(Palette.ink)
                Spacer(minLength: 0)
                (figure(card.left, size: 26, relativeTo: .title1)
                    + Text(card.isOver ? " over" : " left").font(.system(size: 13, weight: .semibold)).foregroundColor(Palette.ink3))
                    .foregroundStyle(card.isOver ? Palette.vermilion : Palette.ink)
            }
            MeterBar(card: card)
                .frame(height: 26)
                .padding(.top, 10)
            HStack {
                Text(card.footLeft)
                Spacer()
                Text(card.footRight)
            }
            .font(.system(size: 13, weight: .semibold))
            .monospacedDigit()
            .foregroundStyle(card.isOver ? Palette.vermilion : Palette.ink3)
            .padding(.top, 8)
        }
        .padding(.horizontal, 20)
        .padding(.top, 18)
        .padding(.bottom, 16)
        .overlay(alignment: .top) {
            if !isFirst { Rectangle().fill(Palette.rule).frame(height: 1) }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(card.spoken)
    }
}

/// A recessed track with ink hatching to what's spent, a seal pin at the cap four fifths
/// along, vermilion cross-hatch past it, and a plum tick where an even pace would be today.
private struct MeterBar: View {
    let card: BudgetCard

    var body: some View {
        GeometryReader { proxy in
            let width = proxy.size.width
            ZStack(alignment: .topLeading) {
                Canvas { context, size in
                    let track = CGRect(x: 0, y: 7, width: size.width * capAt, height: 12)
                    context.fill(Path(roundedRect: track, cornerRadius: 6), with: .color(Palette.sunk))
                    var inTrack = context
                    inTrack.clip(to: Path(roundedRect: track, cornerRadius: 6))
                    let spent = CGRect(x: 0, y: track.minY, width: size.width * card.meter.spent, height: track.height)
                    inTrack.fill(Path(spent), with: .color(Palette.ink.opacity(0.18)))
                    hatch(&inTrack, in: spent, color: Palette.ink, degrees: 115)
                    if card.meter.past > 0 {
                        let past = CGRect(x: size.width * capAt, y: track.minY, width: size.width * card.meter.past, height: track.height)
                        var beyond = context
                        // Rounded at its far end; its near end sits under the cap's seal.
                        beyond.clip(to: Path(roundedRect: past, cornerRadius: 6))
                        hatch(&beyond, in: past, color: Palette.vermilion, degrees: 115)
                        hatch(&beyond, in: past, color: Palette.vermilion, degrees: 65)
                    }
                    let tick = size.width * card.pace
                    context.fill(Path(roundedRect: CGRect(x: tick - 1, y: 3, width: 2, height: 20), cornerRadius: 1), with: .color(Palette.plum))
                }
                Seal(size: 26, color: card.isOver ? Palette.vermilion : Palette.ink, isPin: true)
                    .offset(x: width * capAt - 13)
            }
        }
    }
}
