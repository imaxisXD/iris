import Foundation

/// Keeps the writer's numbers through a tone. A rewrite moves its words about, so unlike a Fix
/// (`NumberGuard`) nothing lines up change by change: the numbers of the whole draft are held
/// against the numbers of the whole answer, by what they're worth and not by how they're written.
/// "3pm" is "3:00 PM", "1.5k" is "1,500" and "1 lakh 20 hazaar" is "1,20,000".
///
/// Nearly every number a tone writes differently is right, and undoing a right one is a mistake
/// the writer never made. So one is put back only when there's no doubt about it: exactly one of
/// the writer's numbers is gone, exactly one they never gave has come, and the two plainly stand
/// for the same thing (`isTheSameThing`). Anything else is left as the model wrote it.
public enum ToneNumbers {
    /// `toned`, with the writer's number where the model wrote another one in its place.
    public static func keepingNumbers(of original: String, in toned: String) -> String {
        guard original != toned, hasDigit(original), hasDigit(toned) else { return toned }
        let was = Side(original), now = Side(toned)
        let lost = distinct(was.amounts.filter { !now.has($0) })
        guard lost.count == 1, let old = lost.first, !old.isRough, !old.mayBeScaled else { return toned }
        let news = now.amounts.filter { !was.has($0) }
        guard distinct(news).count == 1, let new = news.first, !was.countsInOtherWords, !new.mayBeScaled, !new.isRough,
              isTheSameThing(old, new), !isWorkedOut(old, new, was, now)
        else { return toned }
        var out = toned
        for amount in news.reversed() {
            out.replaceSubrange(amount.range, with: old.written(inPlaceOf: amount))
        }
        return out
    }

    // MARK: Whether one number stands in for another

    /// Whether `new` is what became of `old`: they count the same kind of thing, and something
    /// besides being the only two left ties them together.
    private static func isTheSameThing(_ old: Amount, _ new: Amount) -> Bool {
        // "$5" for "₹5", "1000 g" for "1 kg", "Q3" for "3": not one number changed into another.
        if let a = old.currency, let b = new.currency, a != b { return false }
        if old.isPercent != new.isPercent || old.isName != new.isName { return false }
        if let a = old.unit, let b = new.unit, a != b { return false }
        // "20 plants" and "200 rupees" are two things.
        if (old.noun ?? old.unit) != nil, old.currency == nil, new.currency != nil { return false }
        // "They asked for 6.5 lakhs, it was 4 before" to "4 lakhs" says what the writer meant.
        if old.bare == new.bare, old.isScaled != new.isScaled { return false }

        if old.isTime || new.isTime {
            // "6" became "6:30", or one time became another.
            if old.currency != nil || new.currency != nil || old.isPercent { return false }
            if old.isTime && new.isTime { return true }
            if old.lead != nil, old.lead == new.lead, !old.clock.isEmpty, !new.clock.isEmpty { return true }
            return !Set(old.clock.map { $0 / 60 }).isDisjoint(with: new.clock.map { $0 / 60 })
        }
        let sameKind = (old.currency != nil && new.currency != nil) || old.isPercent
            || (old.unit != nil && old.unit == new.unit) || (old.noun != nil && old.noun == new.noun)
        if sameKind { return true }
        // "at 4" became "at 40", "line 3" became "line 5". A word that leads anything says little:
        // "the 30 broken ones" isn't "the 170 good ones".
        if let lead = old.lead, lead == new.lead,
           !(weakLeads.contains(lead) && old.noun != new.noun) { return true }
        // Zeros added or dropped: "1000000" became "10,000,000".
        if old.significant == new.significant, max(old.worth, new.worth) >= 100 { return true }
        // A slip in a long number: "4471" became "4417".
        return isASlip(old.digits, new.digits)
    }

    /// Whether the new number is the old one with something else the writer said worked into it, and
    /// so may well be right. Most often that's a word beside the smaller of the two: "10 grand" is
    /// "10,000" and "3 score" is "60", in slang and languages nobody listed. The word is gone from
    /// the other text because the number took it in, and the bare number put back would lose it.
    private static func isWorkedOut(_ old: Amount, _ new: Amount, _ was: Side, _ now: Side) -> Bool {
        if old.isTime || new.isTime {
            // "an hour after 3pm" is 4 PM.
            return Set(old.clock.map { $0 / 60 }).isDisjoint(with: new.clock.map { $0 / 60 })
                && ["hour", "hr", "min", "minute", "late", "later", "earlier"].contains(where: was.says)
        }
        let a = old.worth, b = new.worth
        guard a > 0, b > 0 else { return false }
        // "98" is "1998".
        if old.digits.count == 2, new.digits.count == 4, new.digits.hasSuffix(old.digits),
           new.digits.hasPrefix("19") || new.digits.hasPrefix("20") { return true }
        // "3 nights at 2000" is 6,000 in all, and 50 a day is 350 a week.
        let ratio = max(a, b) / min(a, b)
        if [7, 12, 24, 30, 52, 60, 365].contains(ratio) { return true }
        if was.values.contains(where: { v in
            v > 1 && v != a && !old.values.contains(v) && (b == a * v || b * v == a || b == a + v || b == abs(a - v))
        }) { return true }
        guard ratio >= 2, let word = b > a ? old.follower : new.follower else { return false }
        return !(b > a ? now : was).says(word)
    }

    private static func isASlip(_ a: String, _ b: String) -> Bool {
        let x = Array(a), y = Array(b)
        guard min(x.count, y.count) >= 4, abs(x.count - y.count) <= 1 else { return false }
        var start = 0
        while start < min(x.count, y.count), x[start] == y[start] { start += 1 }
        var i = x.count, j = y.count
        while i > start, j > start, x[i - 1] == y[j - 1] { i -= 1; j -= 1 }
        // What's between the ends they share: one digit, or two that changed places.
        return max(i, j) - start <= 1
            || (i - start == 2 && j - start == 2 && x[start] == y[start + 1] && x[start + 1] == y[start])
    }

    /// One of each number, however many times it's said.
    private static func distinct(_ amounts: [Amount]) -> [Amount] {
        amounts.reduce(into: []) { found, next in
            if !found.contains(where: { !$0.values.isDisjoint(with: next.values) && $0.digits == next.digits }) {
                found.append(next)
            }
        }
    }

    // MARK: One number

    struct Amount {
        /// The digits, their marks, and what multiplies them: "1.5k", "$10,000,000" without its
        /// "$", "50 thousand". Not a unit, nor "am" and "pm".
        var range: Range<String.Index>
        /// The same as it was typed, in plain digits.
        var text: String
        var digits: String
        /// What it can be worth: "1.500" is 1.5 or 1500.
        var values: Set<Double>
        /// The times it can be, in minutes from twelve: "5", "5:00" and "17:00" are all 300.
        var clock: Set<Int> = []
        var isTime = false
        /// "am" or "pm" as it was typed, with the space before it.
        var half = ""
        var currency: String?
        var isPercent = false
        /// A measure or a stretch of time, in one spelling: "kgs" is "kg", "din" is "day".
        var unit: String?
        /// The word after it, when that isn't a unit: "boxes" in "3 boxes".
        var noun: String?
        /// The word after it, when nothing here knows what it means.
        var follower: String?
        /// "5m", "2 mil", "5 K": a multiplier or a unit, there's no telling which.
        var mayBeScaled = false
        /// The word right before it: "line" in "line 3".
        var lead: String?
        /// The long numbers it and its neighbours spell together: "98765" of "98765 43210".
        var partOf: Set<String> = []
        /// Part of a name or a version: "Q3", "0.9.14".
        var isName = false
        /// "half past 6", "6ish": the model may write another number and be right.
        var isRough = false
        /// Its multiplier is a word an English answer can't take back: "50 hazaar".
        var scaledInHindi = false
        /// Its digits and marks without the multiplier, and whether it had one.
        var bare: String
        var isScaled = false
        var scale = 1.0

        var worth: Double { values.max() ?? 0 }
        var significant: String {
            var s = Substring(digits)
            while s.first == "0" { s = s.dropFirst() }
            while s.last == "0" { s = s.dropLast() }
            return String(s)
        }

        func written(inPlaceOf new: Amount) -> String {
            if scaledInHindi {
                return worth.rounded() == worth && worth < 1e15 ? String(Int64(worth)) : text
            }
            return isTime && new.half.isEmpty ? text + half : text
        }
    }

    // MARK: Every number of a text

    struct Side {
        private(set) var amounts: [Amount] = []
        /// Every value said in it, in figures or words, and what neighbours make together.
        private(set) var values: Set<Double> = []
        private var times: Set<Int> = []
        private var hours: Set<Int> = []
        private var digits: Set<String> = []
        private var words: Set<String> = []
        /// Numbers in words this can't read: one the answer has in figures may be one of these.
        private(set) var countsInOtherWords = false

        init(_ text: String) {
            amounts = ToneNumbers.amounts(in: text)
            // "between 2 and 3 lakh": the first is in lakhs too, or may be.
            for i in amounts.indices.dropLast() where amounts[i].scale == 1 && amounts[i + 1].scale > 1 {
                let gap = text[amounts[i].range.upperBound..<amounts[i + 1].range.lowerBound].lowercased()
                let word = gap.trimmingCharacters(in: .whitespaces)
                guard ["-", "–", "to", "or", "and", "se", "ya", ",", ", maybe"].contains(word) else { continue }
                amounts[i].values.formUnion(amounts[i].values.map { $0 * amounts[i + 1].scale })
                amounts[i].mayBeScaled = true
            }
            for a in amounts {
                values.formUnion(a.values)
                if a.isTime { times.formUnion(a.clock) } else { hours.formUnion(a.clock) }
                digits.insert(a.digits)
            }
            // "98765 43210" is one phone number, "1 lakh 20 hazaar" one amount, "7 30" one time.
            for i in amounts.indices {
                var joined = amounts[i].digits, sum = amounts[i].worth
                for j in amounts.indices[(i + 1)...].prefix(5) {
                    let gap = text[amounts[j - 1].range.upperBound..<amounts[j].range.lowerBound]
                    guard gap.count <= 12 else { break }
                    if j == i + 1, let hour = amounts[i].clock.first, !amounts[i].values.isEmpty,
                       !amounts[j].values.isEmpty, amounts[j].worth < 60 {
                        times.insert(hour / 60 * 60 + Int(amounts[j].worth))
                    }
                    if amounts[j].worth < sum {
                        sum += amounts[j].worth
                        values.insert(sum)
                    }
                    if !gap.contains(where: { $0.isLetter || $0.isNewline }) {
                        joined += amounts[j].digits
                        if joined.count >= 7 {
                            digits.insert(joined)
                            for k in i...j { amounts[k].partOf.insert(joined) }
                        }
                    }
                }
            }
            // Both scans follow the text. Once an amount ends before a word,
            // it cannot overlap that word or any later one.
            var next = 0
            let words = ToneNumbers.words(of: text).filter { word in
                while next < amounts.count && amounts[next].range.upperBound <= word.range.lowerBound {
                    next += 1
                }
                return next == amounts.count || !amounts[next].range.overlaps(word.range)
            }.map(\.word)
            values.formUnion(ToneNumbers.spelledOut(words))
            countsInOtherWords = words.contains { ToneNumbers.hindiNumbers.contains($0) }
            self.words = Set(words.map(ToneNumbers.singular))
        }

        func says(_ word: String) -> Bool { words.contains(ToneNumbers.singular(word)) }

        /// Whether this text gives the number too, however it's written.
        func has(_ a: Amount) -> Bool {
            if !values.isDisjoint(with: a.values) { return true }
            // An hour alone is only a time beside something that's surely one: "4" is "4:00", but
            // "4" isn't "16".
            if !times.isDisjoint(with: a.clock) || (a.isTime && !hours.isDisjoint(with: a.clock)) { return true }
            // "1030" for "10:30", "0.9.14", and a phone number however it's spaced.
            if digits.contains(a.digits), a.isTime || a.isName || a.digits.count >= 7 || a.values.isEmpty { return true }
            return !digits.isDisjoint(with: a.partOf)
        }
    }

    // MARK: Reading

    static func amounts(in text: String) -> [Amount] {
        var out: [Amount] = []
        var i = text.startIndex
        while i < text.endIndex {
            guard isDigit(text[i]) else { i = text.index(after: i); continue }
            let start = i
            while i < text.endIndex {
                if isDigit(text[i]) {
                    i = text.index(after: i)
                } else if ".,:'’".contains(text[i]), case let next = text.index(after: i),
                          next < text.endIndex, isDigit(text[next]) {
                    i = next
                } else {
                    break
                }
            }
            if let amount = amount(in: text, start..<i) {
                out.append(amount)
                i = max(i, amount.range.upperBound)
            }
        }
        return out
    }

    /// The number whose digits are `run`; nil for the "1." and "2)" of a list.
    private static func amount(in text: String, _ run: Range<String.Index>) -> Amount? {
        let before = text[..<run.lowerBound], after = text[run.upperBound...]
        if let mark = after.first, ".)".contains(mark),
           before.last(where: { !" \t*_-•".contains($0) })?.isNewline ?? true,
           after.dropFirst().first?.isWhitespace ?? false {
            return nil
        }
        let plain = String(text[run].map { c in c.wholeNumberValue.map { Character(String($0)) } ?? c })
        var a = Amount(range: run, text: plain, digits: plain.filter(\.isNumber), values: values(of: plain),
                       bare: plain)

        // What comes after, touching it or a word on.
        let suffix = after.prefix(while: isWordCharacter)
        let gap = suffix.isEmpty ? after.prefix { $0 == " " || $0 == "\u{A0}" || $0 == "-" } : ""
        let next = suffix.isEmpty && gap.count == 1 ? after[gap.endIndex...].prefix(while: isWordCharacter) : ""
        var follows = suffix.isEmpty ? next : suffix
        var word = follows.lowercased()

        a.isName = before.last.map(isWordCharacter) ?? false
        if plain.contains(":") {
            a.isTime = !a.clock(plain).isEmpty
            a.clock = a.clock(plain)
        }
        if ["st", "nd", "rd", "th"].contains(suffix.lowercased()) {
            a.range = run.lowerBound..<suffix.endIndex
            a.text += suffix
            follows = ""
            word = ""
        } else if let scale = scales[word] {
            // "5k" is 5,000; "5 k" may be a run.
            let isSure = scale.isSure && !(suffix.isEmpty && scale.onlyTouching)
            let scaled = scale.by.flatMap { by in a.values.map { $0 * by } }
            a.values = isSure ? Set(scaled) : a.values.union(scaled)
            a.mayBeScaled = !isSure
            a.scale = scale.by[0]
            if isSure {
                a.range = run.lowerBound..<follows.endIndex
                a.text += String(text[run.upperBound..<follows.endIndex])
                a.scaledInHindi = scale.isHindi
                a.isScaled = true
                let rest = text[follows.endIndex...]
                follows = rest.first == " " ? rest.dropFirst().prefix(while: isWordCharacter) : ""
                word = follows.lowercased()
            }
        }

        // "5pm", "5 p.m.", "5 baje", "5 o'clock".
        let tail = text[a.range.upperBound...].prefix(8).lowercased()
        let spoken = tail.drop { $0 == " " || $0 == "\u{A0}" }
        if let half = ["a.m.", "p.m.", "am", "pm"].first(where: { spoken.hasPrefix($0) }),
           !(spoken.dropFirst(half.count).first.map(isWordCharacter) ?? false) {
            a.isTime = true
            a.half = String(text[a.range.upperBound...].prefix(tail.count - spoken.count + half.count))
        } else if ["baje", "baj", "bajkar", "बजे", "बज", "बजकर", "o'clock", "o’clock", "oclock"].contains(where: { spoken.hasPrefix($0) }) {
            a.isTime = true
        }
        if a.clock.isEmpty {
            if plain.contains(".") { a.clock = a.clock(plain) }
            if let hour = a.values.first, a.values.count == 1, hour == hour.rounded(), (0...24).contains(hour), !a.isName {
                a.clock.insert(Int(hour) % 12 * 60)
            }
        }
        // "70 am" is still said as a time.
        if a.clock.isEmpty, a.half.isEmpty { a.isTime = false }

        // What it counts.
        let lead = before.reversed().drop { $0 == " " }.prefix { !$0.isWhitespace }
        let behind = String(String(lead).reversed()).lowercased()
        a.currency = currencies.first { behind.hasSuffix($0.key) && ($0.key.first?.isLetter != true || behind == $0.key) }?.value
            ?? currencies[word]
        let sign = text[a.range.upperBound...].drop { $0 == " " }.first
        if a.currency == nil, let sign { a.currency = currencies[String(sign)] }
        // "Rs500" is an amount; "Q3", "B12" and "0.9.14" are names of things.
        a.isName = (a.isName && a.currency == nil) || (a.values.isEmpty && !a.isTime)
        a.isPercent = sign == "%" || ["percent", "percentage", "pct", "फीसदी", "प्रतिशत"].contains(word)
        if !a.isTime, a.currency == nil, !a.isPercent, !word.isEmpty {
            a.unit = units[word]
            if a.unit == nil, word.count > 2, !smallWords.contains(word) { a.noun = singular(word) }
            if a.unit == nil, !smallWords.contains(word), !tinyWords.contains(word) { a.follower = word }
        }
        // "half past 6", "half of the 80", "saadhe 6", "6ish", "50+", "the 90s",
        // "5 thirty", "9½".
        let wordBefore = before.reversed().drop { $0 == " " }.prefix(while: isWordCharacter)
        if !wordBefore.isEmpty, !a.isName { a.lead = String(String(wordBefore).reversed()).lowercased() }
        let ahead = before.suffix(48).split { !isWordCharacter($0) }.suffix(3).map { $0.lowercased() }
        a.isRough = ahead.contains { roughWords.contains($0) } || ["ish", "odd", "s"].contains(word)
            || english[word] != nil || sign == "+" || (sign.map { $0.isNumber && !isDigit($0) } ?? false)
        return a
    }

    /// What digits and their marks can be worth. Nothing, for a version or a date in dots.
    private static func values(of s: String) -> Set<Double> {
        let groups = s.split { !$0.isNumber }
        let marks = s.filter { !$0.isNumber }
        guard !marks.contains(":") else { return [] }
        guard let last = groups.last, groups.count > 1 else { return Set([Double(s)].compactMap(\.self)) }
        let whole = Double(groups.joined())
        let split = Double(groups.dropLast().joined() + "." + last)
        if Set(marks).count > 1 {
            // "1,000.50" and "1.000,50".
            return Set([marks.dropLast().contains(marks.last!) ? whole : split].compactMap(\.self))
        }
        // "1,000,000" and "10,00,000".
        let inThousands = last.count == 3 && groups[0].count <= 3
            && groups.dropFirst().dropLast().allSatisfy { $0.count == 3 || ($0.count == 2 && marks.first == ",") }
        if inThousands { return Set([whole, groups.count == 2 ? split : nil].compactMap(\.self)) }
        return groups.count == 2 ? Set([split].compactMap(\.self)) : []
    }

    /// The numbers said in words: "twenty five thousand", "a dozen", "twice".
    private static func spelledOut(_ words: [String]) -> Set<Double> {
        var found: Set<Double> = []
        var total = 0.0, current = 0.0, open = false
        func close() {
            if open { found.insert(total + current) }
            total = 0
            current = 0
            open = false
        }
        for word in words {
            if let n = english[word] {
                found.insert(n)
                // "twenty five" adds up; "two three" are two numbers.
                if open, !(current.truncatingRemainder(dividingBy: 100) >= 20 && n < 10
                    || current.truncatingRemainder(dividingBy: 100) == 0) { close() }
                current += n
                open = true
            } else if let by = ["hundred": 100.0, "thousand": 1e3, "lakh": 1e5, "million": 1e6, "crore": 1e7, "billion": 1e9, "dozen": 12][word] {
                found.insert(by)
                let base = current == 0 ? 1 : current
                if by <= 100 { current = base * by } else { total += base * by; current = 0 }
                open = true
            } else if word != "and" {
                close()
            }
        }
        close()
        return found
    }

    private static func words(of text: String) -> [(word: String, range: Range<String.Index>)] {
        text.split { !isWordCharacter($0) }.map { ($0.lowercased(), $0.startIndex..<$0.endIndex) }
    }

    private static func singular(_ word: String) -> String {
        word.count > 3 && word.hasSuffix("s") && !word.hasSuffix("ss") ? String(word.dropLast()) : word
    }

    /// Letters with the marks that sit on them (a Hindi vowel is one), never a digit.
    private static func isWordCharacter(_ c: Character) -> Bool { c.isLetter }
    private static func isDigit(_ c: Character) -> Bool { c.isNumber && c.wholeNumberValue.map { $0 < 10 } == true }
    private static func hasDigit(_ s: String) -> Bool { s.contains(where: isDigit) }

    // MARK: Words

    private struct Scale {
        /// More than one for a word that's worth something else in another language.
        let by: [Double]
        /// False for a letter that's as often a unit: "5m", "3l".
        var isSure = true
        var isHindi = false
        var onlyTouching = false

        init(by: Double..., isSure: Bool = true, isHindi: Bool = false, onlyTouching: Bool = false) {
            self.by = by
            self.isSure = isSure
            self.isHindi = isHindi
            self.onlyTouching = onlyTouching
        }
    }

    private static let scales: [String: Scale] = {
        var all: [String: Scale] = [
            "k": Scale(by: 1e3, onlyTouching: true), "mn": Scale(by: 1e6), "bn": Scale(by: 1e9), "cr": Scale(by: 1e7),
            "m": Scale(by: 1e6, isSure: false), "b": Scale(by: 1e9, isSure: false), "l": Scale(by: 1e5, isSure: false),
            "mil": Scale(by: 1e6, 1e3, isSure: false), "mille": Scale(by: 1e3, isSure: false), "grand": Scale(by: 1e3, isSure: false),
            "hundred": Scale(by: 100), "thousand": Scale(by: 1e3), "million": Scale(by: 1e6), "billion": Scale(by: 1e9),
            "trillion": Scale(by: 1e12), "dozen": Scale(by: 12),
        ]
        for word in ["lakh", "lakhs", "lac", "lacs"] { all[word] = Scale(by: 1e5) }
        for word in ["crore", "crores"] { all[word] = Scale(by: 1e7) }
        for word in ["sau", "सौ"] { all[word] = Scale(by: 100, isHindi: true) }
        for word in ["hazaar", "hazar", "hajar", "hajaar", "हज़ार", "हजार"] { all[word] = Scale(by: 1e3, isHindi: true) }
        for word in ["darjan", "दर्जन"] { all[word] = Scale(by: 12, isHindi: true) }
        all["लाख"] = Scale(by: 1e5, isHindi: true)
        for word in ["करोड़", "करोड"] { all[word] = Scale(by: 1e7, isHindi: true) }
        return all
    }()

    private static let currencies: [String: String] = [
        "$": "$", "usd": "$", "dollar": "$", "dollars": "$", "bucks": "$",
        "₹": "₹", "rs": "₹", "rs.": "₹", "inr": "₹", "rupee": "₹", "rupees": "₹", "rupes": "₹", "rupay": "₹",
        "rupaye": "₹", "rupaya": "₹", "rupye": "₹", "रुपये": "₹", "रुपए": "₹", "रुपया": "₹",
        "€": "€", "eur": "€", "euro": "€", "euros": "€",
        "£": "£", "gbp": "£", "pound": "£", "pounds": "£", "quid": "£", "¥": "¥", "yen": "¥",
        "paise": "paise", "cent": "cent", "cents": "cent",
    ]

    private static let units: [String: String] = {
        let spellings: [String: [String]] = [
            "kg": ["kgs", "kilo", "kilos", "kilogram", "kilograms", "किलो"], "g": ["gm", "gms", "gram", "grams", "ग्राम"],
            "mg": ["milligrams"], "km": ["kms", "kilometer", "kilometers", "kilometre", "kilometres"],
            "m": ["meter", "meters", "metre", "metres", "मीटर"], "cm": ["centimeters", "centimetres"], "mm": [],
            "l": ["ltr", "liter", "liters", "litre", "litres"], "ml": [], "kb": [], "mb": ["mbs"], "gb": ["gbs"], "tb": ["tbs"],
            "mbps": [], "gbps": [], "ft": ["feet", "foot"], "inch": ["inches"], "mile": ["miles"], "lb": ["lbs"], "degree": ["degrees"],
            "second": ["seconds", "sec", "secs"], "minute": ["minutes", "min", "mins", "मिनट"],
            "hour": ["hours", "hr", "hrs", "ghanta", "ghante", "घंटा", "घंटे"], "day": ["days", "din", "दिन"],
            "people": ["ppl", "person", "persons", "log", "लोग"], "piece": ["pieces", "pc", "pcs"],
            "week": ["weeks", "wk", "wks", "hafta", "hafte", "हफ्ता", "हफ्ते"],
            "month": ["months", "mahina", "mahine", "महीना", "महीने"], "year": ["years", "yr", "yrs", "saal", "साल"],
        ]
        return spellings.reduce(into: [:]) { all, entry in
            for word in [entry.key] + entry.value { all[word] = entry.key }
        }
    }()

    private static let english: [String: Double] = {
        var all: [String: Double] = [
            "half": 0.5, "couple": 2, "pair": 2, "both": 2, "single": 1, "once": 1, "twice": 2, "thrice": 3,
            "no": 0, "none": 0, "first": 1, "second": 2, "third": 3, "fifth": 5, "eighth": 8, "ninth": 9, "twelfth": 12,
            "twentieth": 20, "thirtieth": 30, "noon": 12, "midnight": 12,
        ]
        let ones = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
                    "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"]
        for (n, word) in ones.enumerated() {
            all[word] = Double(n)
            if n > 3, all[word + "th"] == nil { all[word + "th"] = Double(n) }
        }
        for (n, word) in ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"].enumerated() {
            all[word] = Double(n * 10 + 20)
        }
        return all
    }()

    /// Hindi numbers, in either alphabet, except the ones that are also everyday words ("do",
    /// "teen", "ek"). They aren't worked out, only noticed.
    private static let hindiNumbers: Set<String> = [
        "char", "chaar", "paanch", "panch", "chhe", "chhah", "saat", "aath", "nau", "das", "dus", "gyarah", "barah", "baarah",
        "terah", "chaudah", "pandrah", "solah", "satrah", "atharah", "unnees", "bees", "pachees", "pachis", "tees", "chalis",
        "chaalis", "pachas", "pachaas", "saath", "sattar", "assi", "nabbe", "sau", "hazaar", "hazar", "hajar", "lakh", "crore",
        "dedh", "dhai", "dhaai", "saadhe", "sadhe", "sava", "savva", "paune", "pauna", "aadha", "aadhe", "adha",
        "दो", "तीन", "चार", "पाँच", "पांच", "छह", "छः", "छे", "सात", "आठ", "नौ", "दस", "ग्यारह", "बारह", "तेरह", "चौदह", "पंद्रह",
        "सोलह", "सत्रह", "अठारह", "उन्नीस", "बीस", "पच्चीस", "तीस", "चालीस", "पचास", "साठ", "सत्तर", "अस्सी", "नब्बे", "सौ",
        "हज़ार", "हजार", "लाख", "करोड़", "डेढ़", "ढाई", "साढ़े", "सवा", "पौने", "आधा", "आधे",
    ]

    private static let roughWords: Set<String> = [
        "half", "quarter", "double", "saadhe", "sadhe", "sava", "savva", "paune", "pauna", "साढ़े", "सवा", "पौने",
    ]

    private static let weakLeads: Set<String> = [
        "the", "a", "an", "and", "or", "of", "is", "are", "was", "were", "be", "have", "has", "had", "with", "ka", "ki", "ke", "hai",
    ]

    private static let tinyWords: Set<String> = [
        "a", "i", "u", "am", "an", "as", "at", "be", "by", "do", "go", "he", "if", "im", "in", "is", "it", "me", "my", "no", "of",
        "ok", "on", "or", "so", "to", "up", "us", "we", "ya", "yo", "ka", "ki", "ke", "ko", "se", "me", "pe", "na", "का", "की", "के",
        "को", "से", "में", "पर", "है", "हैं", "तक", "और",
    ]

    private static let smallWords: Set<String> = [
        "and", "the", "for", "from", "with", "but", "are", "was", "were", "has", "have", "had", "this", "that", "which", "who",
        "please", "pls", "today", "tomorrow", "tonight", "yesterday", "because", "since", "then", "than", "when", "will", "can",
        "could", "should", "would", "not", "now", "just", "only", "also", "before", "after", "until", "till", "per", "each",
        "every", "more", "less", "extra", "off", "out", "into", "onto", "there", "here", "you", "your", "our", "they", "she",
        "his", "her", "its", "all", "any", "some", "other", "another", "new", "old", "tak", "aur", "hai", "hain", "hua",
        "mein", "main", "wala", "wale", "wali", "bhi", "toh",
    ]
}

private extension ToneNumbers.Amount {
    /// The time of "5:30", "5.30" or "17:00:00", in minutes from twelve.
    func clock(_ s: String) -> Set<Int> {
        let parts = s.split { !$0.isNumber }
        guard (2...3).contains(parts.count), parts.dropFirst().allSatisfy({ $0.count == 2 }),
              let hour = Int(parts[0]), let minute = Int(parts[1]), hour <= 24, minute < 60
        else { return [] }
        return [hour % 12 * 60 + minute]
    }
}
