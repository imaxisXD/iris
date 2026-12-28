import Foundation

/// A tone says the same things another way, but on a long text the model sometimes skips some of
/// them: 27 sentences in a row were gone from a 5,400-character message, and the answer ended as any
/// other does. As with a list (`MissingList`), the writer is told and decides.
///
/// Three things have to be true at once, since a warning that's wrong is worse than one that's missed.
/// Sentences left no trace in the answer, the answer is shorter by about as much as they said, and it
/// has no sentences of its own that could be them. The first alone is also true of a sentence said in
/// other words, or written in English for the first time; the second alone is also true of a text that
/// said everything twice; and without the third, a tone that tightens every sentence makes room for a
/// few said in other words to look missing.
enum MissingText {
    /// A shorter text is easy to check by eye.
    static let shortest = 8
    /// Fewer than this, or a smaller part than one in `part`, can be a tone at work: two greetings that
    /// became one, a remark that went into the sentence before it.
    static let fewest = 4
    static let part = 0.15
    /// How much shorter the answer has to be, in what the missing sentences say; and the most it may
    /// say that no sentence of the draft does.
    static let shorter = 0.5

    /// The sentences of `draft` that aren't in `answer`, when that's a good part of them. The lines
    /// of a list are `MissingList`'s. Not for a translation: none of its words are the draft's.
    static func lost(from answer: String, of draft: String) -> LostLines? {
        let size = count(draft), left = size - count(answer)
        guard left > 0 else { return nil }
        let prose = draft.split(whereSeparator: \.isNewline).filter { MissingList.item(in: $0) == nil }
        let telling = prose.flatMap { sentences(in: $0) }.map { ($0, Set(MissingList.words(of: $0))) }.filter { $0.1.count >= 3 }
        guard telling.count >= shortest else { return nil }
        // Looked for in one place, not all over: in a long answer most words are somewhere.
        // Two sentences at a time, for one that was split.
        let said = answer.split(whereSeparator: \.isNewline).flatMap { sentences(in: $0) }
        let places = said.indices.map { MissingList.Said(said[$0...min($0 + 1, said.count - 1)].joined(separator: " ")) }
        let gone = telling.filter { _, words in
            !places.contains { place in words.count(where: place.has) * 2 >= words.count }
        }.map(\.0)
        guard gone.count >= fewest, Double(gone.count) >= part * Double(telling.count) else { return nil }
        let enough = shorter * Double(gone.reduce(0) { $0 + count($1) })
        // And the other way round: what the answer says that isn't in the draft.
        // Its lists too: one the answer kept isn't new.
        let written = draft.split(whereSeparator: \.isNewline).flatMap { sentences(in: $0) }
        let drafted = written.indices.map { MissingList.Said(written[$0...min($0 + 1, written.count - 1)].joined(separator: " ")) }
        let new = said.filter { line in
            let words = Set(MissingList.words(of: line))
            return !words.isEmpty && !drafted.contains { place in words.count(where: place.has) * 2 >= words.count }
        }
        guard Double(left) >= enough, Double(new.reduce(0) { $0 + count($1) }) < enough else { return nil }
        return LostLines(lines: gone.map(String.init), of: telling.count, sentences: true)
    }

    private static func count(_ text: some StringProtocol) -> Int { text.split(whereSeparator: \.isWhitespace).count }

    /// A line's sentences, without the spaces between them. "3.5" and "f.lux" end none.
    static func sentences(in line: Substring) -> [Substring] {
        var found: [Substring] = [], start = line.startIndex, ended = false
        for i in line.indices {
            if ended, line[i].isWhitespace {
                found.append(line[start..<i])
                start = i
            }
            // A closing quote or bracket still belongs to the sentence it ends.
            ended = ".!?".contains(line[i]) || (ended && "\"')\u{201D}\u{2019}]".contains(line[i]))
        }
        found.append(line[start...])
        return found.map { $0.trimmingPrefix(while: \.isWhitespace) }.filter { !$0.isEmpty }
    }
}
