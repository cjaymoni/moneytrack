#if DEBUG
import Foundation

extension Ledger {
    /// Fills an empty ledger with a few weeks of believable Ghanaian money so every screen
    /// has something to show: three accounts, a month of spending, budgets (one over),
    /// planned rent that takes the wallet below zero, and four statement lines waiting.
    ///
    /// Debug builds only, and only into a ledger with no accounts: it never touches real data.
    /// - Returns: whether anything was written.
    @discardableResult
    public func seedSampleIfEmpty(today: Date = Date(), calendar: Calendar = .current) async throws -> Bool {
        guard try await accounts().isEmpty else { return false }
        _ = try await seedCategories()
        let cedi = "GHS"
        let byName = Dictionary(try await categories().map { ($0.name, $0.id) }, uniquingKeysWith: { first, _ in first })
        func day(_ offset: Int, hour: Int = 12) -> Date {
            let start = calendar.startOfDay(for: today)
            return calendar.date(byAdding: DateComponents(day: offset, hour: hour), to: start) ?? today
        }

        let wallet = try await openAccount(name: "MoMo wallet", kind: .momo, currency: cedi, openingMinorUnits: 120_000)
        let current = try await openAccount(name: "GCB current", kind: .bank, currency: cedi, openingMinorUnits: 840_000)
        let cash = try await openAccount(name: "Cash", kind: .cash, currency: cedi, openingMinorUnits: 25_000)

        struct Line { let account: AccountDto; let offset: Int; let direction: Direction; let minor: Int64; let label: String; let category: String?; let status: TxStatus }
        let lines: [Line] = [
            Line(account: current, offset: -27, direction: .in, minor: 650_000, label: "Salary", category: "Salary", status: .confirmed),
            Line(account: wallet, offset: -20, direction: .out, minor: 18_450, label: "Melcom groceries", category: "Food & groceries", status: .confirmed),
            Line(account: wallet, offset: -14, direction: .out, minor: 6_500, label: "Uber to Osu", category: "Transport", status: .confirmed),
            // Two left unfiled, for Sort into categories to group.
            Line(account: wallet, offset: -12, direction: .out, minor: 20_000, label: "Kwame Fuel", category: nil, status: .confirmed),
            Line(account: wallet, offset: -5, direction: .out, minor: 15_000, label: "Kwame Fuel", category: nil, status: .confirmed),
            Line(account: wallet, offset: -9, direction: .out, minor: 12_000, label: "Papaye", category: "Eating out", status: .confirmed),
            Line(account: wallet, offset: -6, direction: .out, minor: 9_800, label: "Chop bar with Kofi", category: "Eating out", status: .confirmed),
            Line(account: wallet, offset: -4, direction: .out, minor: 21_300, label: "Shoprite Accra Mall", category: "Food & groceries", status: .confirmed),
            Line(account: wallet, offset: -2, direction: .out, minor: 4_000, label: "Trotro fares", category: "Transport", status: .confirmed),
            // Typed in by hand; the statement below carries the same purchase, so checking it
            // offers "It's the same one".
            Line(account: wallet, offset: -2, direction: .out, minor: 14_260, label: "Maxmart", category: "Food & groceries", status: .confirmed),
            Line(account: wallet, offset: -3, direction: .out, minor: 21_000, label: "Bolt rides this week", category: "Transport", status: .confirmed),
            Line(account: cash, offset: -3, direction: .out, minor: 3_500, label: "Kelewele", category: "Eating out", status: .confirmed),
            Line(account: wallet, offset: -1, direction: .out, minor: 15_000, label: "ECG prepaid", category: "Utilities", status: .confirmed),
            Line(account: current, offset: 0, direction: .out, minor: 45_000, label: "DSTV and internet", category: "Utilities", status: .pending),
        ]
        _ = try await recordTransfer(from: current.id, to: wallet.id, minorUnits: 350_000, currency: cedi,
                                     label: "To MoMo wallet", bookedAt: day(-25))
        for line in lines {
            _ = try await record(accountId: line.account.id, direction: line.direction, minorUnits: line.minor, currency: cedi,
                                 label: line.label, bookedAt: day(line.offset), status: line.status,
                                 categoryId: line.category.flatMap { byName[$0] })
        }

        let todayWire = Self.day(today, calendar)
        for (name, cap) in [("Food & groceries", Int64(60_000)), ("Transport", 20_000), ("Eating out", 20_000)] {
            _ = try await store.createBudget(
                budget: NewBudgetDto(categoryId: byName[name], period: .monthly,
                                     cap: MoneyDto(minorUnits: cap, currency: cedi), warnAtBps: 8_000),
                today: todayWire)
        }
        let offset = Int32(calendar.timeZone.secondsFromGMT(for: today))
        _ = try await store.createRecurring(
            series: NewRecurringDto(accountId: wallet.id, direction: .out, amount: MoneyDto(minorUnits: 380_000, currency: cedi),
                                    categoryId: byName["Rent & housing"], label: "Rent to Mr Owusu", counterparty: nil,
                                    freq: .monthly, interval: 1, startsOn: Self.day(day(9), calendar), endsOn: nil, offsetSeconds: offset),
            today: todayWire)
        _ = try await topUp(today: today, calendar: calendar)

        let statement = """
        Date,Description,Amount
        \(Self.day(day(-2), calendar)),POS PURCHASE MAXMART,-142.60
        \(Self.day(day(-2), calendar)),MOMO TRANSFER FROM AMA,300.00
        \(Self.day(day(-1), calendar)),BOLT RIDE,-38.00
        \(Self.day(day(-1), calendar)),VODAFONE AIRTIME,-20.00
        """
        let mapping = CsvMappingDto(delimiter: .comma, skipRows: 0, hasHeader: true, date: 0, dateFormat: .yearMonthDay,
                                    amount: .signed(column: 2), label: 1, counterparty: nil, reference: nil, balance: nil)
        _ = try await store.importStatement(accountId: wallet.id, fileName: "momo-sample.csv", format: .csv,
                                            content: Data(statement.utf8), mapping: mapping,
                                            zone: ZoneTable.make(timeZone: calendar.timeZone, from: day(-30), through: day(1)))
        return true
    }
}
#endif
