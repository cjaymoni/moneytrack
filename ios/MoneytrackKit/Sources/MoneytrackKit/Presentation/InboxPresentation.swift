import Foundation

/// What a waiting line's possible duplicate is called above it: certain when the bank's own
/// reference matches, otherwise only a likeness of amount, day and words.
public func suspectHeading(_ suspect: InboxSuspectDto) -> String {
    suspect.certain ? "Already in the ledger, with the same bank reference" : "Might already be in the ledger"
}

/// One warning per other waiting line that reads the same as `line`, naming where it came from.
public func twinLines(_ line: InboxLineDto) -> [String] {
    line.twins.map { twin in
        let place: String
        switch (twin.fileName, twin.lineNo) {
        case let (name?, number?): place = "\(name), line \(number)"
        case let (name?, nil): place = name
        default: place = "another file"
        }
        return "Also in \(place): \(twin.label)"
    }
}

/// What adding a line is called: plain when nothing looks like it, "anyway" when something does.
public func addLineTitle(_ line: InboxLineDto) -> String {
    line.suspects.isEmpty ? "Add to ledger" : "Add anyway"
}
