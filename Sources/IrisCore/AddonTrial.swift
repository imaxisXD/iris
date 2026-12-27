import Foundation

/// Keeps an add-on that ends the program while it's loaded from doing so every time. A note is written
/// before each try and taken away after it, so one that's still there means the last try never got to
/// its end.
public struct AddonTrial: Sendable {
    /// A computer switched off in the middle of a try looks just like a crash, so once isn't enough to
    /// give the add-on up.
    static let mostFailed = 2

    let note: URL

    public init(note: URL) { self.note = note }

    /// Whether this load may have the add-on: not right after a try that never ended, and not at all once
    /// that has happened `mostFailed` times in a row. Nor when the note can't be written: then the
    /// next load wouldn't know. After a yes, call `end()` once the add-on is in, or was refused.
    public func begin() -> Bool {
        let (failed, trying) = read()
        if trying {
            _ = write("\(failed + 1)")
            return false
        }
        return failed < Self.mostFailed && write("\(failed) trying")
    }

    public func end() { try? FileManager.default.removeItem(at: note) } // dropped: the next load counts it, and says so

    /// What was fetched isn't the file it should be. It counts like a try that never ended, so it's
    /// fetched once more and not for ever.
    public func refuse() { _ = write("\(read().failed + 1)") }

    /// Whether there's no point in fetching it again.
    public var isGivenUp: Bool { read().failed >= Self.mostFailed }

    private func read() -> (failed: Int, trying: Bool) {
        // dropped: no note, nothing failed
        let said = (try? String(contentsOf: note, encoding: .utf8))?.split(whereSeparator: \.isWhitespace) ?? []
        return (min(99, max(0, said.first.flatMap { Int($0) } ?? 0)), said.last == "trying")
    }

    private func write(_ text: String) -> Bool {
        do {
            try FileManager.default.createDirectory(at: note.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data((text + "\n").utf8).write(to: note, options: .atomic)
            return true
        } catch { return false }
    }
}
