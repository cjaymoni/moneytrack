import Foundation

// What Settings says about backups, erasing and appearance. Android's wording, word for word.

/// The suffix every backup is saved under.
public let backupExtension = "mtbackup"

/// Said with every passphrase prompt, because it is the one thing that cannot be undone.
public let passphraseWarning =
    "You'll need this passphrase to restore. It isn't stored anywhere, and no one can recover it if you forget it."

/// Said under "Erase everything".
public let eraseHelp =
    "Deletes every account, transaction, budget, category and rule on this phone, and the key that locked them. Backups you've saved are not touched."

/// Said in the confirmation, after when the last backup was saved.
public let eraseWarning = "This can't be undone. Without a backup, what's on this phone is gone for good."

/// Said when a passphrase does not open a picked file. A wrong passphrase and a file that is
/// not a backup look the same, by design.
public let wrongPassphrase = "That passphrase doesn't open this file. Check it, or pick a different file."

/// Said for a backup made by a newer build.
public let newerBackup = "This backup was made by a newer version of Moneytrack. Update the app, then try again."

/// A backup older than this, or none at all, gets a nudge.
public let backupDueAfter: TimeInterval = 30 * 24 * 60 * 60

/// The most a picked file may hold: far beyond any ledger, short of filling the phone.
public let mostBackupBytes = 512 * 1024 * 1024

/// Why `passphrase` cannot be used for a new backup, or `nil` if it can. Characters are counted
/// as the store counts them, after composing accents, so the two never disagree.
public func passphraseProblem(_ passphrase: String, confirmation: String, fewest: Int) -> String? {
    if passphrase.precomposedStringWithCanonicalMapping.unicodeScalars.count < fewest { return "Use at least \(fewest) characters." }
    if passphrase != confirmation { return "The two passphrases don't match." }
    return nil
}

/// The name a backup made on `day` is saved under.
public func backupFileName(_ day: Date, words: DateWords) -> String { "moneytrack-backup-\(words.isoDay(day)).\(backupExtension)" }

/// `From Wednesday 2 December 2026: 3 accounts and 412 transactions.`
public func backupSummaryText(_ summary: BackupSummaryDto, words: DateWords) -> String {
    let holds = "\(counted(summary.accounts, "account")) and \(counted(summary.transactions, "transaction"))"
    guard let written = try? Date(summary.writtenAt, strategy: .iso8601) else { return "It holds \(holds)." }
    return "From \(words.long(written)): \(holds)."
}

/// When the last backup was saved, and whether another is due.
public func lastBackupText(_ last: Date?, now: Date, words: DateWords) -> String {
    guard let last else { return "Not backed up yet." }
    if now.timeIntervalSince(last) > backupDueAfter { return "Last backed up \(words.long(last)). It's time for a new one." }
    return "Last backed up \(words.long(last))."
}

/// What to say when a backup step fails: a newer backup says so, the store's own refusal is
/// shown when there is one, and otherwise `fallback`.
public func backupRefusal(_ error: Error, _ fallback: String) -> String {
    if case .SchemaTooNew = error as? StoreError { return newerBackup }
    return refusalOr(error, fallback)
}

/// Said when a restore would send a shared ledger's members rows they may never have had,
/// in the same words as on Android.
public func shareWarning(_ rows: UInt32) -> String {
    "Restoring this backup will send \(counted(rows, "item")) to everyone you share this ledger with, "
        + "and they may not have seen them before."
}

private func counted(_ count: UInt32, _ noun: String) -> String { count == 1 ? "1 \(noun)" : "\(count) \(noun)s" }

/// Light or dark: following the phone, or fixed. The raw value is how it is stored, never renamed.
public enum Appearance: String, CaseIterable, Sendable {
    case auto, light, dark

    public var label: String { rawValue.prefix(1).uppercased() + rawValue.dropFirst() }

    /// Reads a stored choice; one this build does not know, written by a newer one, is Auto.
    public init(stored: String?) { self = stored.flatMap(Appearance.init(rawValue:)) ?? .auto }
}
