import Foundation

/// What a tone's answer left out: more than half of the writer's list, or a good part of the
/// sentences (`MissingText`).
public struct LostLines: Equatable, Sendable {
    /// As the writer has them, bullets and all, so they can be looked for in what's pasted.
    public let lines: [String]
    /// How many lines of the list, or sentences, there was anything to look for in.
    public let of: Int
    /// Sentences, not the lines of a list.
    public var sentences = false
}

/// A tone says the same things another way, but the model sometimes answers a long list with its last
/// line alone: 98 parts to order came back as "Please call me if anything is missing", and it looked
/// like any other answer. The writer is told, and decides: the answer is shown as it came.
///
/// A warning that's wrong is worse than one that's missed, so it goes by what is said, not by how it
/// looks: a list folded into one sentence with everything still in it is what a tone is for.
enum MissingList {
    /// A shorter list is easy to check by eye, and easily becomes a sentence.
    static let shortest = 5

    /// Whether this tone means to keep everything. Shorter is asked to cut, and a tone people wrote
    /// themselves may ask for a summary, in any words and any language.
    static func keepsEverything(_ mode: Mode) -> Bool {
        mode.id != Mode.concise.id && Mode.builtInTones.contains { $0.id == mode.id }
    }

    /// The lines of a list in `draft` that left no trace in `answer`, when that's most of them. Not
    /// for a translation: none of its words are the draft's.
    static func lost(from answer: String, of draft: String) -> LostLines? {
        let lines = draft.split(whereSeparator: \.isNewline)
        let list = lines.compactMap { line in item(in: line).map { (line: line, words: Set(words(of: $0))) } }
        guard list.count >= shortest else { return nil }
        // The greeting and the goodbye aren't the list: only what an answer says besides them can be.
        // A word that's on the list as well doesn't tell the two apart.
        let around = lines.filter { item(in: $0) == nil }.joined(separator: "\n")
        let its = Said(around), onList = Set(list.lazy.flatMap(\.words)), parts = pieces(of: answer)
        let besides = max(parts.count - pieces(of: around).count,
                          parts.count(where: { !words(of: $0).contains(where: { !onList.contains($0) && its.has($0) }) }))
        // A list that's still a list was reworded, however little of it can be recognised.
        let kept = answer.split(whereSeparator: \.isNewline).count(where: { item(in: $0) != nil })
        guard max(besides, kept) * 2 < list.count else { return nil }
        // "Need by Friday" on every line says nothing about which of them are left.
        var on: [String: Int] = [:]
        for word in list.lazy.flatMap(\.words) { on[word, default: 0] += 1 }
        let telling = list.map { ($0.line, $0.words.filter { on[$0, default: 0] * 3 <= list.count }) }.filter { !$0.1.isEmpty }
        guard telling.count >= shortest else { return nil }
        let said = Said(answer)
        let gone = telling.filter { !isOneOfARow($0.1) && !$0.1.contains(where: said.has) }
        guard gone.count * 2 > telling.count else { return nil }
        return LostLines(lines: gone.map { $0.0.trimmingCharacters(in: .whitespaces) }, of: telling.count)
    }

    /// What a list line says, without its bullet or number. Nil for any other line.
    static func item(in line: Substring) -> Substring? {
        let line = line.drop(while: \.isWhitespace)
        guard let first = line.first else { return nil }
        var rest: Substring
        if bullets.contains(first) {
            rest = line.dropFirst()
            // "-5 degrees", "*sigh*" and "—what?" aren't bullets; "・牛乳" is one.
            guard let next = rest.first, next.isWhitespace || first == "・" || first == "•" else { return nil }
        } else {
            let open = first == "(" ? line.dropFirst() : line
            let digits = open.prefix(while: { ("0"..."9").contains($0) })
            let mark = digits.isEmpty ? open.prefix(1).filter { $0.isASCII && $0.isLetter } : String(digits)
            guard !mark.isEmpty, mark.count <= 3 else { return nil }
            rest = open.dropFirst(mark.count)
            guard let end = rest.first, ".):、．）".contains(end) else { return nil }
            rest = rest.dropFirst()
            // "3.5 litres" and "9:30 call" start with a number, not with the number of a line.
            guard let next = rest.first, next.isWhitespace || end == "、" || end == "．" || end == "）" else { return nil }
        }
        rest = rest.drop(while: \.isWhitespace)
        return rest.contains(where: { $0.isLetter || $0.isNumber }) ? rest : nil
    }

    /// Whether only a number or a date tells a line from the others: "room 3", "Monday at 9". Six of
    /// those are "rooms 1 to 6", or "every weekday", with nothing lost, so one that isn't named is
    /// never taken for gone. "Monday: dentist" says more.
    private static func isOneOfARow(_ telling: Set<String>) -> Bool {
        telling.allSatisfy { dates.contains($0) || $0.contains(where: \.isNumber) }
    }

    private static let bullets: Set<Character> = ["-", "*", "+", "•", "‣", "▪", "◦", "–", "—", "·", "・", "●", "○", "☐", "☑", "✓"]

    /// The things a text says: its lines, sentences, and what commas and "and" set apart.
    static func pieces(of text: String) -> [String] {
        var pieces: [String] = [], piece = ""
        var before: Character = " "
        let all = text.replacingOccurrences(of: " and ", with: ";").replacingOccurrences(of: " & ", with: ";")
        for (c, next) in zip(all, all.dropFirst() + " ") {
            // The comma in 1,200 and the points in 3.5 and 4.417 set nothing apart.
            let apart = c.isNewline || ";；,，、。！？!?•".contains(c) || (c == "." && !next.isNumber)
            if apart, !(c == "," && before.isNumber && next.isNumber) {
                pieces.append(piece)
                piece = ""
            } else {
                piece.append(c)
            }
            before = c
        }
        return (pieces + [piece]).filter { $0.contains(where: { $0.isLetter || $0.isNumber }) }
    }

    /// The numbers in a line, and its words of three letters or more that aren't in every other line.
    static func words(of text: some StringProtocol) -> [String] {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil)
            .replacingOccurrences(of: "(?<=[0-9]),(?=[0-9]{3})", with: "", options: .regularExpression)
            .split(whereSeparator: { !$0.isLetter && !$0.isNumber })
            .map(String.init)
            .filter { $0.contains(where: \.isNumber) || ($0.count >= 3 && !small.contains($0)) }
    }

    /// Words any answer has, whatever became of the list.
    private static let small: Set<String> = [
        "the", "and", "for", "you", "your", "our", "are", "was", "were", "with", "this", "that", "these", "those", "from",
        "have", "has", "had", "need", "needs", "will", "would", "can", "could", "please", "pls", "plz", "not", "but", "all",
        "any", "get", "got", "its", "his", "her", "him", "she", "they", "them", "their", "who", "what", "when", "where",
        "there", "here", "then", "than", "some", "also", "just", "about", "into", "out", "let", "know", "thanks", "thank",
        "should", "must", "still", "yet", "too", "may", "off", "one",
    ]

    private static let dates: Set<String> = [
        "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday",
        "mondays", "tuesdays", "wednesdays", "thursdays", "fridays", "saturdays", "sundays",
        "mon", "tue", "tues", "wed", "thu", "thur", "thurs", "fri", "sat", "sun",
        "january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december",
        "jan", "feb", "mar", "apr", "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec",
    ]

    /// What an answer says, to look a word up in: "adaptors" is there when it says "adapter".
    struct Said {
        private let whole: Set<String>
        private let starts: Set<String>

        init(_ answer: String) {
            let words = MissingList.words(of: answer)
            whole = Set(words)
            starts = Set(words.lazy.filter { $0.count >= 5 }.map { String($0.prefix(5)) })
        }

        func has(_ word: String) -> Bool {
            if whole.contains(word) { return true }
            guard !word.contains(where: \.isNumber) else { return false }
            if word.count >= 5 { return starts.contains(String(word.prefix(5))) || whole.contains(where: { $0.count >= 3 && word.hasPrefix($0) && word.count <= $0.count + 3 }) }
            // "Bug" is there in "bugs", and "mail" in "mailed".
            return whole.contains { $0.hasPrefix(word) && $0.count <= word.count + 3 }
        }
    }
}
