import Foundation

/// Checks a model "fix" before the user sees it. Small models over-correct:
/// they rewrite sentences that were already fine. The guard measures how much
/// changed and flags rewrites so the UI can say so instead of silently
/// replacing the user's voice.
public enum FixGuard {
    public struct Verdict: Equatable, Sendable {
        public enum Kind: Equatable, Sendable {
            case unchanged  // nothing to fix
            case minor  // looks like a real proofread
            case heavy  // changed a lot: show it, but warn
        }
        public let kind: Kind
        public let text: String
        public let segments: [WordDiff.Segment]
        public var changedWords: Int { FixGuard.changedWords(in: segments) }
    }

    /// Above this share of changed words (on messages long enough to judge), call it a rewrite.
    public static let heavyEditRatio = 0.4
    public static let minWordsToJudge = 6

    /// Judges a corrected text the model's wrappers are already off (`clean`).
    public static func evaluate(original: String, corrected: String) -> Verdict {
        let corrected = preservingOuterWhitespace(of: original, in: corrected)
        if corrected == original {
            return Verdict(kind: .unchanged, text: corrected, segments: original.isEmpty ? [] : [.same(original)])
        }
        let segments = WordDiff.diff(original, corrected)
        let total = max(wordCount(original), 1)
        let kind: Verdict.Kind
        if segments.allSatisfy({ if case .same = $0 { return true } else { return false } }) {
            kind = .unchanged
        } else if total >= minWordsToJudge, Double(changedWords(in: segments)) / Double(total) > heavyEditRatio {
            kind = .heavy
        } else {
            kind = .minor
        }
        return Verdict(kind: kind, text: corrected, segments: segments)
    }

    /// Words changed in a diff. Each run of changes counts the larger of what it removed and
    /// what it added: swapping one word is one change, and so is dropping one or adding one.
    public static func changedWords(in segments: [WordDiff.Segment]) -> Int {
        var changed = 0, removed = 0, added = 0
        for segment in segments {
            switch segment {
            case .removed(let s): removed += wordCount(s)
            case .added(let s): added += wordCount(s)
            case .same:
                changed += max(removed, added)
                removed = 0; added = 0
            }
        }
        return changed + max(removed, added)
    }

    /// Drops emoji the model added that the writer didn't use. Tone prompts ask for no emoji,
    /// but small models still add them; the writer's own emoji (and :shortcodes:) stay.
    public static func removingAddedEmoji(from output: String, keeping input: String) -> String {
        // Every emoji presentation scalar, FE0F, and 20E3 is non-ASCII, so pure ASCII output can skip scanning.
        if output.utf8.allSatisfy({ $0 < 0x80 }) { return output }
        func isEmoji(_ c: Character) -> Bool {
            let scalars = c.unicodeScalars
            guard let first = scalars.first, first.properties.isEmoji else { return false }
            // Explicit text-presentation selector (U+FE0E) always stays text.
            if scalars.contains("\u{FE0E}") { return false }
            if first.properties.isEmojiPresentation { return true }
            // Text-default characters (digits, #, *, ©, ®, ▪) count as emoji only with FE0F or keycap U+20E3.
            return scalars.contains("\u{FE0F}") || scalars.contains("\u{20E3}")
        }
        let allowed = Set(input.filter(isEmoji))
        guard output.contains(where: { isEmoji($0) && !allowed.contains($0) }) else { return output }
        // Tidy only the gap each emoji leaves (a doubled space, a space before punctuation):
        // leading indentation and spacing anywhere else belong to the writer.
        let characters = Array(output)
        var kept = ""
        var inGap = false
        for (index, c) in characters.enumerated() {
            if isEmoji(c), !allowed.contains(c) { inGap = true; continue }
            if inGap {
                let afterSpace = kept.last.map { $0 == " " || $0 == "\t" } ?? true
                if c == " " || c == "\t", afterSpace { continue }
                let next = index + 1 < characters.count ? characters[index + 1] : nil
                // ":" and ";" only when they end a clause, so ":)" and ":tada:" keep their space.
                let closes = c.isNewline || ".,!?".contains(c) || (";:".contains(c) && (next?.isWhitespace ?? true))
                if closes { while kept.last == " " || kept.last == "\t" { kept.removeLast() } }
                inGap = false
            }
            kept.append(c)
        }
        if inGap {
            while kept.last == " " || kept.last == "\t" { kept.removeLast() }
        }
        return kept
    }

    private static let emDashRegex = try! NSRegularExpression(pattern: #"[ \t]*—[ \t]*"#)
    private static let enDashRegex = try! NSRegularExpression(pattern: #"[ \t]+–(?=\s|$)[ \t]*"#)
    private static let capitalizingIRegex = try! NSRegularExpression(
        pattern: #"(?<![\w.'’{}-])(?!(?<=(?m:^)[ \t]{0,12})i\.)i(?=(?:['’](?:m|ll|ve|d))?(?:[\s,!?;"]|\.(?!\w)|$))"#
    )

    /// Replaces em and en dashes the model added, the most recognizable tic of model-written
    /// text; prompts alone don't stop it. A dash the writer typed stays, and so does a range
    /// like "9–5" or "Mon–Fri" (an en dash with no spaces around it).
    public static func replacingAddedDashes(in output: String, keeping input: String) -> String {
        // "word — word", "word—word", "word – word" become "word, word".
        // Check em dashes and en dashes independently so a draft with "—" still drops added " – ".
        var t = !input.contains("—") && output.contains("—") ? replacingDashes(matching: emDashRegex, in: output) : output
        if !input.contains("–"), t.contains("–") {
            t = replacingDashes(matching: enDashRegex, in: t)
        }
        return t
    }

    /// Puts a comma where each dash was, and tidies there only: the commas, spaces and line
    /// breaks in the rest of the text ("1,000", a link, a list) are never touched.
    private static func replacingDashes(matching regex: NSRegularExpression, in text: String) -> String {
        let ns = text as NSString
        var out = ""
        var cursor = 0
        for match in regex.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
            out += ns.substring(with: NSRange(location: cursor, length: match.range.location - cursor))
            cursor = match.range.location + match.range.length
            let next = cursor < ns.length ? ns.substring(with: ns.rangeOfComposedCharacterSequence(at: cursor)) : nil
            let nextIsNewline = next.map { $0.unicodeScalars.first.map { $0 == "\n" || $0 == "\r" } ?? false } ?? false
            if out.isEmpty || next == nil || nextIsNewline || ",.!?;:".contains(next ?? "") {
                continue  // a dash that opens or ends the text or a line, or sits before punctuation
            }
            let prevScalar = out.unicodeScalars.last
            if prevScalar == "\n" || prevScalar == "\r" {
                out += ns.substring(with: match.range)  // a dash that starts a line (LF or CRLF) is a list's
            } else if let last = out.last, ",.!?;:".contains(last) {
                out += " "
            } else {
                out += ", "
            }
        }
        return out + ns.substring(from: cursor)
    }

    /// "i", "i'm", "i'll", "i've", "i'd" standing alone become "I…", which smaller models
    /// often leave lowercase. Not "i.e.", a list's "i)" or "i." at the start of a line, "option i:",
    /// or anything touching a placeholder.
    public static func capitalizingI(_ text: String) -> String {
        guard text.contains("i") else { return text }
        let ns = text as NSString
        return capitalizingIRegex.stringByReplacingMatches(
            in: text, range: NSRange(location: 0, length: ns.length), withTemplate: "I")
    }

    private static let labelRegexLock = NSLock()
    private static var labelRegexCache: [String: NSRegularExpression] = [:]

    private static func labelRegex(for label: String) -> NSRegularExpression? {
        labelRegexLock.lock()
        defer { labelRegexLock.unlock() }
        if let cached = labelRegexCache[label] { return cached }
        let name = NSRegularExpression.escapedPattern(for: label)
        let pattern = #"^\s*(?:\*\*)?"# + name + #"(?:\s+(?:tone|version|rewrite|message))?(?:\*\*)?\s*[:：]\s*(?:\*\*)?\s*"#
        guard let regex = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) else { return nil }
        if labelRegexCache.count >= 64 {
            labelRegexCache.removeAll(keepingCapacity: true)
        }
        labelRegexCache[label] = regex
        return regex
    }

    private static let preambles = [
        "corrected message:", "corrected text:", "corrected:", "here is the corrected message:",
        "here's the corrected message:", "output:", "rewritten message:",
    ]

    /// Drops the tone's name the model sometimes puts before its answer ("Professional:",
    /// "Professional tone:", "**Friendly:**"), though the prompt asks for no labels. Kept when
    /// the draft itself starts that way: then it's the writer's word, not a label.
    public static func removingLabel(_ text: String, label: String, keeping original: String) -> String {
        guard !label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return text }
        // A tone label is always anchored at the very start of the string, so inspect only the
        // leading window instead of scanning multi-kilobyte drafts for `:` or regex matches.
        let maxProbeUTF16 = min(text.utf16.count, label.utf16.count + 64)
        let probeEnd = text.utf16.index(text.utf16.startIndex, offsetBy: maxProbeUTF16)
        let leading = text[..<probeEnd]
        guard leading.contains(":") || leading.contains("：") else { return text }
        guard let regex = labelRegex(for: label) else { return text }
        func labelled(_ s: String) -> NSRange? {
            let cap = min(s.utf16.count, label.utf16.count + 64)
            return regex.firstMatch(in: s, range: NSRange(location: 0, length: cap))?.range
        }
        guard labelled(original) == nil, let match = labelled(text), let range = Range(match, in: text) else { return text }
        return String(text[range.upperBound...])
    }

    /// Fast whitespace/newline trim avoiding Foundation `NSString` bridging on ASCII text.
    static func fastTrimWhitespace(_ s: String) -> String {
        let utf8 = s.utf8
        guard !utf8.isEmpty else { return s }
        @inline(__always)
        func isASCIIWS(_ b: UInt8) -> Bool {
            b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D || b == 0x0B || b == 0x0C
        }
        var start = utf8.startIndex
        while start < utf8.endIndex && isASCIIWS(utf8[start]) {
            start = utf8.index(after: start)
        }
        if start == utf8.endIndex { return "" }
        var end = utf8.endIndex
        while end > start {
            let prev = utf8.index(before: end)
            if isASCIIWS(utf8[prev]) {
                end = prev
            } else {
                break
            }
        }
        // Only fall back to Foundation Unicode whitespace trimming if boundary byte is non-ASCII.
        if utf8[start] >= 0x80 || utf8[utf8.index(before: end)] >= 0x80 {
            return s.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if start == utf8.startIndex && end == utf8.endIndex { return s }
        return String(s[start..<end])
    }

    /// Strips wrappers small models like to add: "Corrected:", Fix's own tags, the spell
    /// checker's line, code fences and surrounding quotes. A lead-in or quotes the writer put
    /// on their own draft stay.
    public static func clean(_ text: String, keeping input: String) -> String {
        clean(text, keepingTrimmedDraft: fastTrimWhitespace(input))
    }

    static func clean(_ text: String, keepingTrimmedDraft draft: String) -> String {
        var t = fastTrimWhitespace(text)
        // A draft that starts "Output: …" is the writer's word, not the model's wrapper.
        if let firstByte = t.utf8.first {
            let lower = firstByte | 0x20
            if lower == 0x63 || lower == 0x68 || lower == 0x6F || lower == 0x72 {  // c, h, o, r
                for p in preambles
                where t.range(of: p, options: [.anchored, .caseInsensitive]) != nil
                    && draft.range(of: p, options: [.anchored, .caseInsensitive]) == nil
                {
                    t = fastTrimWhitespace(String(t.dropFirst(p.count)))
                }
            }
        }
        let tags = Prompts.messageTags
        if t.hasPrefix(tags.open) { t = fastTrimWhitespace(String(t.dropFirst(tags.open.count))) }
        if t.hasSuffix(tags.close) { t = fastTrimWhitespace(String(t.dropLast(tags.close.count))) }
        if t.hasPrefix("```"), t.hasSuffix("```"), t.count >= 6 {
            t = fastTrimWhitespace(String(t.dropFirst(3).dropLast(3)))
        }
        if let first = t.utf8.first, first == 0x22 || first == 0xE2 {  // '"' or UTF-8 lead of '“'
            for (open, close) in [("\"", "\""), ("“", "”")] where t.hasPrefix(open) && t.hasSuffix(close) && t.count >= 2
                && !(draft.hasPrefix(open) && draft.hasSuffix(close)) {
                let inner = String(t.dropFirst().dropLast())
                if !inner.contains(open) { t = inner }
            }
        }
        return t
    }

    static func preservingOuterWhitespace(of original: String, in text: String) -> String {
        let leading = original.prefix(while: \.isWhitespace)
        let trailing = String(original.reversed().prefix(while: \.isWhitespace).reversed())
        if original.allSatisfy(\.isWhitespace) { return original }
        let inner = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return leading + inner + trailing
    }

    /// Zero-allocation word counter matching `WordDiff.tokenize` + `contains(isLetter || isNumber)`.
    public static func wordCount(_ s: String) -> Int {
        let scalars = s.unicodeScalars
        let end = scalars.endIndex
        var i = scalars.startIndex
        var count = 0

        @inline(__always)
        func classify(_ scalar: UnicodeScalar) -> (word: Bool, alnum: Bool) {
            let v = scalar.value
            if v < 0x80 {
                if (v >= 0x41 && v <= 0x5A) || (v >= 0x61 && v <= 0x7A) || (v >= 0x30 && v <= 0x39) {
                    return (true, true)
                }
                return (v == 0x5F, false)  // '_'
            }
            switch scalar.properties.generalCategory {
            case .uppercaseLetter, .lowercaseLetter, .titlecaseLetter, .modifierLetter, .otherLetter,
                .decimalNumber, .letterNumber, .otherNumber:
                return (true, true)
            case .nonspacingMark, .spacingMark, .enclosingMark:
                return (true, false)
            default:
                return (false, false)
            }
        }

        while i < end {
            let c = classify(scalars[i])
            if c.word {
                var hasAlnum = c.alnum
                i = scalars.index(after: i)
                while i < end {
                    let sCur = scalars[i]
                    let nextClass = classify(sCur)
                    if nextClass.word {
                        if nextClass.alnum { hasAlnum = true }
                        i = scalars.index(after: i)
                    } else if sCur.value == 0x27 || sCur.value == 0x2019 {
                        let afterApos = scalars.index(after: i)
                        if afterApos < end {
                            let afterClass = classify(scalars[afterApos])
                            if afterClass.word {
                                if afterClass.alnum { hasAlnum = true }
                                i = scalars.index(after: afterApos)
                                continue
                            }
                        }
                        break
                    } else {
                        break
                    }
                }
                if hasAlnum { count += 1 }
                continue
            }

            // Placeholder `{{\d+}}` counts as a single word token (contains decimal digits).
            if scalars[i].value == 0x7B {
                let i1 = scalars.index(after: i)
                if i1 < end && scalars[i1].value == 0x7B {
                    var j = scalars.index(after: i1)
                    let digitStart = j
                    while j < end {
                        let v = scalars[j].value
                        if (v >= 0x30 && v <= 0x39) || (v >= 0x80 && scalars[j].properties.generalCategory == .decimalNumber) {
                            j = scalars.index(after: j)
                        } else {
                            break
                        }
                    }
                    if j > digitStart && j < end && scalars[j].value == 0x7D {
                        let close2 = scalars.index(after: j)
                        if close2 < end && scalars[close2].value == 0x7D {
                            count += 1
                            i = scalars.index(after: close2)
                            continue
                        }
                    }
                }
            }
            i = scalars.index(after: i)
        }
        return count
    }
}
