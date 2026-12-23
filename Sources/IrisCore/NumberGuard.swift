import Foundation

/// Keeps the writer's numbers through a Fix. Grammar never needs a different number, and a wrong
/// one ("iOS 26" to "iOS 16", a time, a price) is the mistake a reader can't spot, so a number
/// the model changed, dropped or made up is put right and the rest of its fix stays.
///
/// How a number is written may change, as long as it's the same number: "5 30" to "5:30", "21th"
/// to "21st", "1000" to "1,000", "2" to "two", "5 5 pm" to "5 pm". So may texting ("gr8", "b4")
/// and where it stands ("12 March" to "March 12"): a number that only moved is never touched,
/// because putting "back" one of two that swapped places would make the very mistake this stops.
public enum NumberGuard {
    /// `corrected`, with the writer's number wherever the model wrote another one.
    public static func keepingNumbers(of original: String, in corrected: String) -> String {
        guard original != corrected, hasDigit(original) || hasDigit(corrected) else { return corrected }
        let had = Set(numbers(in: original).map(\.digits)), has = Set(numbers(in: corrected).map(\.digits))
        guard had != has else { return corrected }
        let segments = WordDiff.diff(original, corrected)
        // In a rewrite, or a translation the language check missed, words don't line up with the
        // writer's: one number can still stand in for another, but no change can be undone alone.
        let words = FixGuard.wordCount(original)
        let rewritten = words >= FixGuard.minWordsToJudge
            && Double(FixGuard.changedWords(in: segments)) / Double(words) > FixGuard.heavyEditRatio

        let news = has.subtracting(had), lost = had.subtracting(has)
        // Each change is taken out to the spaces round it, so a number the diff cuts at its marks
        // ("2,499" is three pieces to it) is looked at whole.
        var out = "", tail = "", removed = "", added = ""
        var open = false
        func flush() {
            guard open else { return }
            out += hasDigit(removed) || hasDigit(added)
                ? settle(removed: removed, added: added, rewritten: rewritten, news: news, lost: lost) : added
            removed = ""
            added = ""
            open = false
        }
        func change() {
            guard !open else { return }
            removed = tail
            added = tail
            tail = ""
            open = true
        }
        for segment in segments {
            switch segment {
            case .removed(let s):
                change()
                removed += s
            case .added(let s):
                change()
                added += s
            case .same(let s):
                var rest = Substring(s)
                if open {
                    let glued = s.prefix { !$0.isWhitespace }
                    removed += glued
                    added += glued
                    rest = s[glued.endIndex...]
                    if rest.isEmpty { continue }
                    flush()
                }
                let word = rest.lastIndex(where: \.isWhitespace).map { rest.index(after: $0) } ?? rest.startIndex
                out += rest[..<word]
                tail = String(rest[word...])
            }
        }
        flush()
        return out + tail
    }

    /// What one change should read: the model's words where they keep the numbers, those words
    /// with the writer's number put back where the two line up, or the writer's own.
    private static func settle(
        removed: String, added: String, rewritten: Bool, news: Set<String>, lost: Set<String>
    ) -> String {
        let was = numbers(in: removed), now = numbers(in: added)
        guard was.contains(where: { lost.contains($0.digits) }) || now.contains(where: { news.contains($0.digits) }),
              was.map(\.digits).joined() != now.map(\.digits).joined()
        else { return added }
        // Undoing a whole change is only safe when it's a few words.
        let small = !rewritten && FixGuard.wordCount(removed) <= 4 && FixGuard.wordCount(added) <= 4
        if now.isEmpty {
            let words = Set(added.lowercased().split(whereSeparator: { !$0.isLetter }).map(String.init))
            let fine = was.allSatisfy { number in
                !lost.contains(number.digits)
                    || number.isTexting
                    || !words.isDisjoint(with: spelled)
                    || !words.isDisjoint(with: soundsLike[number.digits] ?? [])
            }
            return fine || !small ? added : removed
        }
        if was.isEmpty {
            // "five" to "5" is the same number; anything else is one the writer never gave.
            let words = Set(removed.lowercased().split(whereSeparator: { !$0.isLetter }).map(String.init))
            return !words.isDisjoint(with: spelled) || !small ? added : removed
        }
        if was.count == now.count {
            var out = added
            for (old, new) in zip(was, now).reversed() where lost.contains(old.digits) && news.contains(new.digits) {
                out.replaceSubrange(new.range, with: old.token)
            }
            return out
        }
        return small ? removed : added
    }

    struct Number {
        /// Its digits alone, so "1,000" is "1000" and "5:30" is "530".
        let digits: String
        /// As written, with the letters and marks that touch it: "21st", "$5.50", "10-12".
        let token: String
        let range: Range<String.Index>
        /// Digits standing in for sounds, inside or in front of a word: "gr8", "b4", "2moro".
        let isTexting: Bool
    }

    static func numbers(in text: String) -> [Number] {
        guard hasDigit(text) else { return [] }
        var out: [Number] = []
        var i = text.startIndex
        while i < text.endIndex {
            guard text[i].isLetter || isDigit(text[i]) else { i = text.index(after: i); continue }
            var end = i
            // Letters and digits, and a mark between two digits: "5:30", "1,000", "10-12", "3/4".
            while end < text.endIndex {
                let c = text[end]
                if c.isLetter || isDigit(c) {
                    end = text.index(after: end)
                } else if ".,:/-–'’".contains(c), end > i, isDigit(text[text.index(before: end)]),
                          case let next = text.index(after: end), next < text.endIndex, isDigit(text[next]) {
                    end = next
                } else {
                    break
                }
            }
            let token = String(text[i..<end])
            let digits = token.compactMap { $0.wholeNumberValue.map(String.init) }.joined()
            if !digits.isEmpty {
                out.append(Number(digits: digits, token: token, range: i..<end, isTexting: texting(token)))
            }
            i = end
        }
        return out
    }

    /// Letters against a digit that aren't an ending or a unit people write there.
    private static func texting(_ token: String) -> Bool {
        let lower = token.lowercased()
        guard lower.contains(where: \.isLetter), lower.filter(isDigit).count <= 2 else { return false }
        if let first = lower.first, first.isLetter {
            // "gr8", "l8r", "b4", "m8": small letters. "Q3", "V2", "H2O" are names of things.
            return token.first?.isLowercase == true && !["v", "p", "h", "q", "s", "e", "k"].contains(lower.prefix(while: \.isLetter))
        }
        let tail = lower.drop(while: isDigit)
        return tail.count >= 3 && !["min", "mins", "sec", "secs", "hrs", "days", "day", "pcs", "gbp", "usd", "inr", "eur", "mbps", "kwh"].contains(String(tail))
    }

    private static let soundsLike: [String: Set<String>] = [
        "1": ["won"], "2": ["to", "too"], "4": ["for"], "8": ["ate"],
    ]
    private static let spelled: Set<String> = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
        "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty",
        "fifty", "sixty", "seventy", "eighty", "ninety", "hundred", "thousand", "million", "billion", "lakh", "crore",
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "half", "twice",
    ]

    private static func isDigit(_ c: Character) -> Bool { c.isNumber && c.wholeNumberValue != nil }
    private static func hasDigit(_ s: String) -> Bool {
        s.utf8.contains { $0 >= 0x30 && $0 <= 0x39 } || s.unicodeScalars.contains { $0.value >= 0x80 && $0.properties.generalCategory == .decimalNumber }
    }
}
