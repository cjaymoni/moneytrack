import MoneytrackKit
import SwiftUI
import UIKit

/// Export a report on a month or a year, as a PDF to read or send, or a CSV for a spreadsheet.
/// The file is made first, then handed to the share sheet, where Save to Files, Mail and the
/// rest are; a failure to make it is said here and leaves nothing behind.
struct ReportSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var choice = ReportChoice(today: Date())
    @State private var made: URL?
    @State private var problem: String?
    @State private var isMaking = false

    private var calendar: Calendar { model.words.calendar }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Covers", selection: $choice.span) {
                        ForEach(ReportSpan.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    HStack {
                        Button { choice = choice.earlier(calendar) } label: { Image(systemName: "chevron.left") }
                            .disabled(!choice.canGoEarlier(calendar))
                            .accessibilityLabel(choice.span == .month ? "Previous month" : "Previous year")
                        Spacer()
                        Text(choice.period(model.words).title).font(.headline).foregroundStyle(Palette.ink)
                        Spacer()
                        Button { choice = choice.later(today: Date(), calendar: calendar) } label: { Image(systemName: "chevron.right") }
                            .disabled(!choice.canGoLater(today: Date(), calendar: calendar))
                            .accessibilityLabel(choice.span == .month ? "Next month" : "Next year")
                    }
                    .buttonStyle(.borderless)
                    .tint(Palette.action)
                }
                .listRowBackground(Palette.surface)
                Section {
                    Picker("Format", selection: $choice.format) {
                        ForEach(ReportFormat.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)
                } footer: {
                    Text(choice.format.help)
                }
                .listRowBackground(Palette.surface)
                if let made {
                    Section {
                        ShareLink(item: made) {
                            Label("Share or save \(made.lastPathComponent)", systemImage: "square.and.arrow.up")
                                .font(.body.weight(.semibold))
                        }
                        .tint(Palette.action)
                    } footer: {
                        Text("Save to Files keeps a copy on this phone or in iCloud Drive.")
                    }
                    .listRowBackground(Palette.surface)
                }
                FormProblem(text: problem)
            }
            .paperForm()
            .navigationTitle("Export a report")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close") { dismiss() }.disabled(isMaking) }
                ToolbarItem(placement: .confirmationAction) {
                    if isMaking {
                        ProgressView()
                    } else {
                        Button("Make", action: make).bold().tint(Palette.action)
                    }
                }
            }
            .onChange(of: choice) { discard() }
            #if DEBUG
            // `-makeReport YES` makes this month's PDF on open, so it can be checked without a tap.
            .task { if UserDefaults.standard.bool(forKey: "makeReport") { make() } }
            #endif
            .onDisappear(perform: discard)
        }
    }

    /// Makes the chosen report into a file in the app's own temporary folder.
    private func make() {
        guard !isMaking, let ledger = model.ledger else { return }
        discard()
        isMaking = true
        problem = nil
        let chosen = choice
        let words = model.words
        Task {
            do {
                let period = chosen.period(words)
                let url = FileManager.default.temporaryDirectory.appendingPathComponent(chosen.fileName(words))
                try? FileManager.default.removeItem(at: url)
                switch chosen.format {
                case .csv:
                    let text = try await ledger.reportCsv(from: period.firstDay, through: period.lastDay, calendar: words.calendar)
                    try Data(text.utf8).write(to: url, options: .atomic)
                case .pdf:
                    let report = try await ledger.report(from: period.firstDay, through: period.lastDay, calendar: words.calendar)
                    try ReportPDF.data(report, period: period, words: words).write(to: url, options: .atomic)
                }
                made = url
            } catch {
                problem = refusalOr(error, "The report could not be made. Nothing in the ledger has changed.")
            }
            isMaking = false
        }
    }

    /// Removes a made report the person has moved on from; the share sheet has its own copy.
    private func discard() {
        guard let made else { return }
        try? FileManager.default.removeItem(at: made)
        self.made = nil
    }
}

/// Draws a laid-out report as an A4 PDF. Where everything goes is MoneytrackKit's.
enum ReportPDF {
    static func data(_ report: ReportDto, period: ReportPeriod, words: DateWords) -> Data {
        let pages = layOutReport(report, period: period, madeOn: Date(), words: words) { text, style in
            Double((text as NSString).size(withAttributes: attributes(style, isMuted: false)).width)
        }
        let bounds = CGRect(x: 0, y: 0, width: reportPageWidth, height: reportPageHeight)
        return UIGraphicsPDFRenderer(bounds: bounds).pdfData { context in
            for page in pages {
                context.beginPage()
                for item in page { draw(item, in: context.cgContext) }
            }
        }
    }

    private static func attributes(_ style: ReportTextStyle, isMuted: Bool) -> [NSAttributedString.Key: Any] {
        [
            .font: UIFont.systemFont(ofSize: style.size, weight: style.isBold ? .semibold : .regular),
            .foregroundColor: isMuted ? mutedInk : UIColor.black,
        ]
    }

    private static func draw(_ item: ReportItem, in context: CGContext) {
        switch item {
        case let .text(text, x, baseline, style, isEndAligned, isMuted):
            let attributes = attributes(style, isMuted: isMuted)
            let font = UIFont.systemFont(ofSize: style.size, weight: style.isBold ? .semibold : .regular)
            let width = (text as NSString).size(withAttributes: attributes).width
            let origin = CGPoint(x: isEndAligned ? x - width : x, y: baseline - font.ascender)
            (text as NSString).draw(at: origin, withAttributes: attributes)
        case let .rule(fromX, toX, y, isStrong):
            context.setStrokeColor((isStrong ? UIColor.black : ruleInk).cgColor)
            context.setLineWidth(isStrong ? 0.8 : 0.4)
            context.move(to: CGPoint(x: fromX, y: y))
            context.addLine(to: CGPoint(x: toX, y: y))
            context.strokePath()
        }
    }

    /// Printed greys, the same on paper whatever the phone's appearance.
    private static let mutedInk = UIColor(white: 0.4, alpha: 1)
    private static let ruleInk = UIColor(white: 0.75, alpha: 1)
}
