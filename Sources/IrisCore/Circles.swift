import Foundation

/// Notices an answer that goes in circles: a small model can lose its place in a long text and write
/// one sentence over and over until it runs out of room, which on a long message took a minute.
struct Circles {
    /// The same stretch of text this many times in a row...
    static let times = 3
    /// ...each at least this long, in UTF-8 bytes: "ha ha ha" and a row of dashes are nothing, and a
    /// shorter stretch counts once enough of them follow each other.
    static let shortest = 40, longest = 600

    let draft: String
    private var lookAgainAt = shortest * times

    init(draft: String) { self.draft = draft }

    /// Whether `written`, as it grows, has started going in circles. Looks every few words only.
    mutating func started(in written: String) -> Bool {
        guard written.utf8.count >= lookAgainAt else { return false }
        lookAgainAt = written.utf8.count + 160
        return Self.end(written, draft: draft)
    }

    /// Whether `written` ends going in circles. A writer who says the same thing three times in a
    /// row may be answered in kind.
    static func end(_ written: String, draft: String) -> Bool { end(of: written) && !repeatsItself(draft) }

    /// The end of `text` is one stretch, `times` in a row.
    private static func end(of text: String) -> Bool {
        let b = Array(text.utf8.suffix(longest * times)), n = b.count
        guard n >= shortest * times else { return false }
        for length in shortest...min(longest, n / times) {
            var i = n - 1
            let from = n - length * (times - 1)
            while i >= from, b[i] == b[i - length] { i -= 1 }
            if i < from, hasLetters(b[(n - length)...]) { return true }
        }
        return false
    }

    /// Anywhere in `text`, something of a few letters or more stands `times` in a row.
    private static func repeatsItself(_ text: String) -> Bool {
        let b = Array(text.utf8)
        for length in 6...longest where length * times <= b.count {
            var run = 0
            for i in length..<b.count {
                run = b[i] == b[i - length] ? run + 1 : 0
                if run >= length * (times - 1), hasLetters(b[(i - length + 1)...i]) { return true }
            }
        }
        return false
    }

    private static func hasLetters(_ bytes: ArraySlice<UInt8>) -> Bool {
        bytes.contains { $0 >= 0x80 || (0x41...0x5A).contains($0) || (0x61...0x7A).contains($0) }
    }
}
