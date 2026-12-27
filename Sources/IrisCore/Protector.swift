import Foundation

/// Swaps things the model must never touch (Slack mentions, channels, emoji
/// shortcodes, links, code, emails, glossary terms) for numbered placeholders
/// before generation, and puts them back afterwards.
///
/// The model only ever sees `{{1}}`, `{{2}}`, ... so it cannot "fix" a name,
/// break a link, or reword a code span. Code pasted without backticks is found by `CodeSpotter`
/// and goes the same way, a whole block to a placeholder.
public struct Protector: Sendable {
    public struct Masked: Sendable, Equatable {
        public let text: String
        public let originals: [String]  // index 0 is placeholder {{1}}
        /// Precomputed set of 1-based placeholder indices actually shown in `text`.
        let shownIndices: Set<Int>

        public init(text: String, originals: [String]) {
            self.text = text
            self.originals = originals
            self.shownIndices = originals.isEmpty
                ? []
                : Protector.placeholderIndices(in: text, maxIndex: originals.count)
        }

        init(text: String, originals: [String], shownIndices: Set<Int>) {
            self.text = text
            self.originals = originals
            self.shownIndices = shownIndices
        }

        /// Nothing is left for a model to write about: the whole message is code, links or names.
        public var isAllProtected: Bool {
            guard !originals.isEmpty else { return false }
            var rest = text
            for index in shownIndices { rest = rest.replacingOccurrences(of: Protector.placeholder(index), with: "") }
            return !rest.contains { $0.isLetter || $0.isNumber }
        }

        public static func == (lhs: Masked, rhs: Masked) -> Bool {
            lhs.text == rhs.text && lhs.originals == rhs.originals
        }
    }

    public enum RestoreError: Error, Equatable {
        /// The model dropped or duplicated placeholders, so restoring would lose content.
        case placeholdersChanged(missing: [Int], duplicated: [Int])
    }

    /// Terms the user never wants changed (product names, SKUs, team jargon).
    public var glossary: [String]

    public init(glossary: [String] = []) {
        self.glossary = glossary
    }

    // Order matters. Text that already looks like a placeholder goes first, while nothing of
    // ours is in the text to confuse it with; then code, so nothing inside code is matched by
    // later patterns.
    private static let builtInPatterns: [String] = [
        placeholderPattern,
        "```[\\s\\S]*?```",  // code block
        "`[^`\\n]+`",  // inline code
        "<[^>\\s]+>",  // Slack raw tokens: <@U123>, <#C123|name>, <https://...|label>
        "https?://[^\\s<>]*[^\\s<>.,!?;:)\\]'\"]",  // URLs, minus trailing punctuation
        // emails: only from where a word starts or the last one ended, or a giant word beside an "@" is
        // read again from each of its letters
        "(?:\\G|(?<![A-Za-z0-9._%+-]))[A-Za-z0-9._%+-]++@[A-Za-z0-9.-]+\\.[A-Za-z]{2,}",
        "(?<![\\w@])@\\w(?:[\\w.\\-]*\\w)?",  // @mentions, minus trailing punctuation
        "(?<![\\w&])#[\\w\\-]+",  // #channels
        ":[a-z0-9_+\\-]+:",  // :emoji:
    ]

    /// Where "`[^`\\n]+`" stands in `builtInPatterns`.
    private static let inlineCodePass = 2

    private static let builtInRegexes: [NSRegularExpression] = builtInPatterns.compactMap {
        try? NSRegularExpression(pattern: $0, options: [])
    }

    private static let editMarkerRegex = try! NSRegularExpression(
        pattern: "(?:[✓✔✅]\u{FE0F}?|§)+", options: []
    )

    private static let glossaryRegexLock = NSLock()
    private static let glossaryRegexCacheLimit = 64
    private nonisolated(unsafe) static var glossaryRegexCache: [[String]: NSRegularExpression] = [:]

    /// Single cached longest-first alternation regex for a glossary, avoiding per-call regex compilation.
    private static func glossaryRegex(for glossary: [String]) -> NSRegularExpression? {
        var seen = Set<String>()
        var terms: [String] = []
        terms.reserveCapacity(glossary.count)
        for raw in glossary {
            let trimmed = raw.trimmingCharacters(in: .whitespaces)
            if !trimmed.isEmpty, seen.insert(trimmed).inserted {
                terms.append(trimmed)
            }
        }
        guard !terms.isEmpty else { return nil }
        terms.sort { lhs, rhs in
            if lhs.count != rhs.count { return lhs.count > rhs.count }
            return lhs < rhs
        }

        glossaryRegexLock.lock()
        if let cached = glossaryRegexCache[terms] {
            glossaryRegexLock.unlock()
            return cached
        }
        glossaryRegexLock.unlock()

        let alternation = terms.map { NSRegularExpression.escapedPattern(for: $0) }.joined(separator: "|")
        let pattern = "(?<!\\w)(?:" + alternation + ")(?!\\w)"
        guard let regex = try? NSRegularExpression(pattern: pattern, options: []) else {
            assertionFailure("Protector pattern \(pattern) doesn't compile")
            return nil
        }

        glossaryRegexLock.lock()
        if glossaryRegexCache.count >= glossaryRegexCacheLimit {
            glossaryRegexCache.removeAll(keepingCapacity: true)
        }
        glossaryRegexCache[terms] = regex
        glossaryRegexLock.unlock()
        return regex
    }

    /// Cheap byte/scalar prefilter so plain prose skips ICU regex + NSString bridging completely.
    private static func mightMatchBuiltIn(passIndex: Int, in text: String) -> Bool {
        let utf8 = text.utf8
        switch passIndex {
        case 0: return containsTwoBytes(utf8, 0x7B, 0x7B)  // "{{"
        case 1: return containsThreeBytes(utf8, 0x60, 0x60, 0x60)  // "```"
        case 2: return utf8.contains(0x60)  // "`"
        case 3: return utf8.contains(0x3C)  // "<"
        case 4: return containsThreeBytes(utf8, 0x3A, 0x2F, 0x2F)  // "://"
        case 5, 6: return utf8.contains(0x40)  // "@"
        case 7: return utf8.contains(0x23)  // "#"
        case 8: return utf8.contains(0x3A)  // ":"
        default: return true
        }
    }

    private static func containsTwoBytes(_ utf8: String.UTF8View, _ a: UInt8, _ b: UInt8) -> Bool {
        var prev: UInt8 = 0
        for byte in utf8 {
            if prev == a && byte == b { return true }
            prev = byte
        }
        return false
    }

    private static func containsThreeBytes(_ utf8: String.UTF8View, _ a: UInt8, _ b: UInt8, _ c: UInt8) -> Bool {
        var p2: UInt8 = 0
        var p1: UInt8 = 0
        for byte in utf8 {
            if p2 == a && p1 == b && byte == c { return true }
            p2 = p1
            p1 = byte
        }
        return false
    }

    private static func containsEditMarker(_ text: String) -> Bool {
        for scalar in text.unicodeScalars {
            let v = scalar.value
            if v == 0x2713 || v == 0x2714 || v == 0x2705 || v == 0x00A7 {
                return true
            }
        }
        return false
    }

    public func mask(_ input: String, maskEditMarkers: Bool = false) -> Masked {
        var text = input
        var originals: [String] = []

        func applyPass(_ regex: NSRegularExpression, passIndex: Int, isGlossaryOrLater: Bool) {
            let whole = NSRange(location: 0, length: (text as NSString).length)
            hide(regex.matches(in: text, range: whole).map(\.range), passIndex: passIndex, isGlossaryOrLater: isGlossaryOrLater)
        }

        func hide(_ ranges: [NSRange], passIndex: Int, isGlossaryOrLater: Bool) {
            guard !ranges.isEmpty else { return }
            let ns = text as NSString

            // Placeholders from earlier passes stay as they are; one a later built-in pattern
            // swallows whole (inside code, say) is expanded back to its true original text before
            // being stored, so every entry in `originals` is verbatim user text and restoration
            // never needs recursive multi-pass substitution. Glossary and edit-marker passes never
            // match inside or across an existing placeholder token (e.g. glossary term "1" or "{").
            let before = originals.count
            let protectedRanges: [NSRange] = before > 0
                ? Self.placeholderRanges(in: text, maxIndex: before)
                : []
            var rebuilt = ""
            rebuilt.reserveCapacity(text.utf8.count)
            var cursor = 0
            for range in ranges {
                let found = ns.substring(with: range)
                if Self.isOurPlaceholder(found, count: before) { continue }
                if !protectedRanges.isEmpty {
                    let touchesProtected = protectedRanges.contains { ph in
                        let hit = NSIntersectionRange(ph, range)
                        guard hit.length > 0 else { return false }
                        if isGlossaryOrLater { return true }
                        let enclosesWhole = range.location <= ph.location
                            && (range.location + range.length) >= (ph.location + ph.length)
                        return !enclosesWhole
                    }
                    if touchesProtected { continue }
                }
                rebuilt += ns.substring(with: NSRange(location: cursor, length: range.location - cursor))
                let original = passIndex > 0 && before > 0
                    ? Self.substitute(found, originals: originals, maxIndex: before, allowed: nil)
                    : found
                originals.append(original)
                rebuilt += Self.placeholder(originals.count)
                cursor = range.location + range.length
            }
            if cursor == 0 { return }
            rebuilt += ns.substring(from: cursor)
            text = rebuilt
        }

        for (passIndex, regex) in Self.builtInRegexes.enumerated() {
            // Code without backticks: after the fenced blocks are out of the way, and before
            // anything inside a line of code (its `quotes`, <T>, #if) can be taken for the message's.
            if passIndex == Self.inlineCodePass {
                hide(CodeSpotter.ranges(in: text).map { NSRange($0, in: text) }, passIndex: passIndex, isGlossaryOrLater: false)
            }
            guard Self.mightMatchBuiltIn(passIndex: passIndex, in: text) else { continue }
            applyPass(regex, passIndex: passIndex, isGlossaryOrLater: false)
        }
        // Glossary runs before edit-marker masking so glossary terms containing `§` or `✓` stay whole.
        if !glossary.isEmpty, let combined = Self.glossaryRegex(for: glossary) {
            applyPass(combined, passIndex: Self.builtInRegexes.count, isGlossaryOrLater: true)
        }
        if maskEditMarkers, Self.containsEditMarker(text) {
            applyPass(Self.editMarkerRegex, passIndex: Self.builtInRegexes.count + 1, isGlossaryOrLater: true)
        }

        let shown: Set<Int> = originals.isEmpty
            ? []
            : Self.placeholderIndices(in: text, maxIndex: originals.count)
        return Masked(text: text, originals: originals, shownIndices: shown)
    }

    public func restore(_ output: String, from masked: Masked) throws -> String {
        guard !masked.originals.isEmpty else { return output }

        let maxIndex = masked.originals.count
        let shown = masked.shownIndices
        // Single zero-regex UTF-8 pass: counts placeholders and substitutes in lockstep so
        // zero-padded forms like "{{01}}" cannot bypass verification and duplicate an original.
        var counts: [Int: Int] = [:]
        counts.reserveCapacity(shown.count)
        var rebuilt = ""
        rebuilt.reserveCapacity(output.utf8.count)
        let utf8 = output.utf8
        var copyStart = utf8.startIndex
        var didSubstitute = false

        Self.forEachPlaceholderUTF8(in: output, maxIndex: maxIndex) { startIdx, endIdx, n in
            counts[n, default: 0] += 1
            if shown.contains(n) {
                rebuilt += output[copyStart ..< startIdx]
                rebuilt += masked.originals[n - 1]
                copyStart = endIdx
                didSubstitute = true
            }
        }

        var missing: [Int] = []
        var duplicated: [Int] = []
        for index in 1...maxIndex where shown.contains(index) {
            let count = counts[index, default: 0]
            if count == 0 { missing.append(index) }
            if count > 1 { duplicated.append(index) }
        }
        guard missing.isEmpty, duplicated.isEmpty else {
            throw RestoreError.placeholdersChanged(missing: missing, duplicated: duplicated)
        }
        if !didSubstitute { return output }
        rebuilt += output[copyStart...]
        return rebuilt
    }

    /// Puts back every placeholder that's in `output`, whole, and leaves the rest: for text
    /// still streaming, which may not have reached them all yet.
    public func restoringWhatsThere(_ output: String, from masked: Masked) -> String {
        guard !masked.originals.isEmpty else { return output }
        // Single left-to-right pass over only the placeholders actually shown in `masked.text`,
        // so restored text containing literal `{{k}}` is never re-scanned and swallowed indices
        // cannot be hallucinated back in.
        return Self.substitute(output, originals: masked.originals, maxIndex: masked.originals.count, allowed: masked.shownIndices)
    }

    /// Incremental streaming restorer that avoids rescanning already-committed prefix bytes on
    /// every partial tick when the streamed text grows monotonically.
    public struct StreamRestorer: Sendable {
        private let masked: Masked
        private var lastSource = ""
        private var lastSourceValid = true
        private var committedUTF8Count = 0
        private var committedRestored = ""
        private var pendingTail = ""
        private var pendingRestored = ""

        public init(masked: Masked) {
            self.masked = masked
        }

        /// O(delta) append-only restoration for monotonically growing streams (zero byte-0 prefix scan).
        public mutating func appendDelta(_ delta: String) -> String {
            lastSourceValid = false
            guard !masked.originals.isEmpty else {
                committedRestored += delta
                return committedRestored
            }
            guard !delta.isEmpty else {
                return pendingTail.isEmpty ? committedRestored : committedRestored + pendingRestored
            }
            pendingTail += delta
            let (safeLen, restoredTail) = Self.restoreIncrementalTail(pendingTail, masked: masked)
            if safeLen == pendingTail.utf8.count {
                committedRestored += restoredTail
                committedUTF8Count += pendingTail.utf8.count
                pendingTail = ""
                pendingRestored = ""
                return committedRestored
            }
            if safeLen > 0 {
                let splitIdx = pendingTail.utf8.index(pendingTail.utf8.startIndex, offsetBy: safeLen)
                let safePrefix = String(pendingTail[..<splitIdx])
                let remainder = String(pendingTail[splitIdx...])
                committedRestored += Protector.substitute(
                    safePrefix, originals: masked.originals,
                    maxIndex: masked.originals.count, allowed: masked.shownIndices)
                committedUTF8Count += safeLen
                pendingTail = remainder
                pendingRestored = Protector.substitute(
                    remainder, originals: masked.originals,
                    maxIndex: masked.originals.count, allowed: masked.shownIndices)
                return committedRestored + pendingRestored
            }
            pendingRestored = restoredTail
            return committedRestored + pendingRestored
        }

        /// Rebuilds incremental state from a full string after a non-monotonic prefix rewrite
        /// (e.g. stripped preamble or closing tag), keeping subsequent `appendDelta` calls O(delta).
        public mutating func reset(to full: String) -> String {
            committedRestored = ""
            committedUTF8Count = 0
            pendingTail = ""
            pendingRestored = ""
            lastSource = ""
            lastSourceValid = false
            return appendDelta(full)
        }

        public mutating func restore(_ current: String) -> String {
            guard !masked.originals.isEmpty else { return current }
            if !Protector.containsTwoBytes(current.utf8, 0x7B, 0x7B) {
                // Hold back a single trailing `{` so a placeholder split as `{` + `{1}}`
                // across chunks is never prematurely committed into `committedRestored`.
                let count = current.utf8.count
                let safeLen = current.utf8.last == 0x7B ? max(0, count - 1) : count
                lastSource = current
                lastSourceValid = true
                pendingTail = ""
                pendingRestored = ""
                committedUTF8Count = safeLen
                if safeLen == count {
                    committedRestored = current
                } else {
                    committedRestored = String(current[..<current.utf8.index(current.utf8.startIndex, offsetBy: safeLen)])
                }
                return current
            }
            // Fast path: `current` extends `lastSource` monotonically past the committed cursor.
            if lastSourceValid, committedUTF8Count > 0, current.utf8.count >= committedUTF8Count,
                Self.utf8PrefixMatches(current, lastSource, count: committedUTF8Count)
            {
                let utf8 = current.utf8
                let tailStart = utf8.index(utf8.startIndex, offsetBy: committedUTF8Count)
                let tail = String(current[tailStart...])
                let (safeLen, restoredTail) = Self.restoreIncrementalTail(tail, masked: masked)
                if safeLen == tail.utf8.count {
                    committedRestored += restoredTail
                    committedUTF8Count = utf8.count
                    lastSource = current
                    return committedRestored
                }
                let result = committedRestored + restoredTail
                if safeLen > 0 {
                    let safeTail = String(tail[..<tail.utf8.index(tail.utf8.startIndex, offsetBy: safeLen)])
                    committedRestored += Protector.substitute(
                        safeTail, originals: masked.originals,
                        maxIndex: masked.originals.count, allowed: masked.shownIndices)
                    committedUTF8Count += safeLen
                    lastSource = current
                }
                return result
            }

            // Prefix changed (e.g. preamble stripped or closing tag removed): rebuild cursor cleanly.
            pendingTail = ""
            pendingRestored = ""
            let (safeLen, restoredAll) = Self.restoreIncrementalTail(current, masked: masked)
            if safeLen == current.utf8.count {
                committedRestored = restoredAll
                committedUTF8Count = safeLen
            } else {
                let safePrefix = String(current[..<current.utf8.index(current.utf8.startIndex, offsetBy: safeLen)])
                committedRestored = Protector.substitute(
                    safePrefix, originals: masked.originals,
                    maxIndex: masked.originals.count, allowed: masked.shownIndices)
                committedUTF8Count = safeLen
            }
            lastSource = current
            lastSourceValid = true
            return restoredAll
        }

        private static func utf8PrefixMatches(_ a: String, _ b: String, count: Int) -> Bool {
            let ua = a.utf8
            let ub = b.utf8
            guard ua.count >= count, ub.count >= count else { return false }
            var ia = ua.startIndex
            var ib = ub.startIndex
            var remaining = count
            while remaining > 0 {
                if ua[ia] != ub[ib] { return false }
                ia = ua.index(after: ia)
                ib = ub.index(after: ib)
                remaining -= 1
            }
            return true
        }

        /// Returns `(safeCommitUTF8Length, restoredString)` where `safeCommitUTF8Length` stops
        /// before any trailing incomplete `{{...` sequence so a split placeholder across chunks
        /// is still restored once the closing `}}` arrives.
        private static func restoreIncrementalTail(_ tail: String, masked: Masked) -> (Int, String) {
            let utf8 = tail.utf8
            let count = utf8.count
            var safeLen = count
            // Hold back a trailing partial placeholder ("{", "{{", "{{1", "{{12}") so next chunk can complete it.
            var scan = utf8.endIndex
            var steps = 0
            while scan > utf8.startIndex && steps < 16 {
                let prev = utf8.index(before: scan)
                let b = utf8[prev]
                if b == 0x7B {  // '{'
                    var open = prev
                    if open > utf8.startIndex {
                        let beforeOpen = utf8.index(before: open)
                        if utf8[beforeOpen] == 0x7B { open = beforeOpen }
                    }
                    safeLen = utf8.distance(from: utf8.startIndex, to: open)
                    break
                }
                if !((b >= 0x30 && b <= 0x39) || b == 0x7D) {
                    break
                }
                scan = prev
                steps += 1
            }
            safeLen = Self.backOffPlaceholderStart(utf8, safeLen)
            let restored = Protector.substitute(
                tail, originals: masked.originals,
                maxIndex: masked.originals.count, allowed: masked.shownIndices)
            return (safeLen, restored)
        }

        /// Moves a commit point back past any unfinished placeholder it ends in (`{`, `{{`,
        /// `{{12`, `{{12}`), however many digits, so committed text never ends partway into one.
        /// Committed text is reused whenever the next text starts with the same bytes, including
        /// a rewritten one, so a placeholder the next text completes across that point would
        /// otherwise stay raw ("{" committed, then "{{1}}" shown as "{{1}}").
        private static func backOffPlaceholderStart(_ utf8: String.UTF8View, _ length: Int) -> Int {
            var end = utf8.index(utf8.startIndex, offsetBy: length)
            while end > utf8.startIndex {
                var i = end
                var closed = false
                if utf8[utf8.index(before: i)] == 0x7D {  // "{{12}"
                    i = utf8.index(before: i)
                    closed = true
                }
                var digits = i
                while digits > utf8.startIndex {
                    let b = utf8[utf8.index(before: digits)]
                    guard b >= 0x30 && b <= 0x39 else { break }
                    digits = utf8.index(before: digits)
                }
                if digits < i {
                    // "{{12" or "{{12}": back to before its "{{", if it has one.
                    guard utf8.distance(from: utf8.startIndex, to: digits) >= 2,
                        utf8[utf8.index(before: digits)] == 0x7B,
                        utf8[utf8.index(digits, offsetBy: -2)] == 0x7B
                    else { break }
                    end = utf8.index(digits, offsetBy: -2)
                } else if !closed, utf8[utf8.index(before: end)] == 0x7B {
                    end = utf8.index(before: end)  // "{" or "{{"
                } else {
                    break
                }
            }
            return utf8.distance(from: utf8.startIndex, to: end)
        }
    }

    /// What the model sees in place of the `n`th protected piece (counting from 1).
    public static func placeholder(_ n: Int) -> String { "{{\(n)}}" }
    /// Matches any placeholder, for code that must treat one as a single word.
    public static let placeholderPattern = #"\{\{\d+\}\}"#

    /// Fast zero-regex UTF-8 scanner matching `\{\{(\d+)\}\}` where `1 <= Int(digits) <= maxIndex`.
    private static func forEachPlaceholderUTF8(
        in text: String, maxIndex: Int,
        body: (_ start: String.Index, _ end: String.Index, _ index: Int) -> Void
    ) {
        let utf8 = text.utf8
        let end = utf8.endIndex
        var i = utf8.startIndex
        while i < end {
            if utf8[i] == 0x7B {
                let i1 = utf8.index(after: i)
                if i1 < end && utf8[i1] == 0x7B {
                    var j = utf8.index(after: i1)
                    let digitStart = j
                    var value = 0
                    var overflow = false
                    while j < end {
                        let b = utf8[j]
                        if b >= 0x30 && b <= 0x39 {
                            if !overflow {
                                let (mul, mOv) = value.multipliedReportingOverflow(by: 10)
                                let (sum, sOv) = mul.addingReportingOverflow(Int(b - 0x30))
                                if mOv || sOv { overflow = true } else { value = sum }
                            }
                            j = utf8.index(after: j)
                        } else {
                            break
                        }
                    }
                    if j > digitStart && j < end && utf8[j] == 0x7D {
                        let close2 = utf8.index(after: j)
                        if close2 < end && utf8[close2] == 0x7D {
                            let matchEnd = utf8.index(after: close2)
                            if !overflow && value >= 1 && value <= maxIndex {
                                body(i, matchEnd, value)
                            }
                            i = matchEnd
                            continue
                        }
                    }
                }
            }
            i = utf8.index(after: i)
        }
    }

    private static func placeholderRanges(in text: String, maxIndex: Int) -> [NSRange] {
        guard containsTwoBytes(text.utf8, 0x7B, 0x7B) else { return [] }
        var out: [NSRange] = []
        let utf16 = text.utf16
        var lastIdx = text.startIndex
        var lastUTF16Offset = 0
        forEachPlaceholderUTF8(in: text, maxIndex: maxIndex) { startIdx, endIdx, _ in
            let startOff = lastUTF16Offset + utf16.distance(from: lastIdx, to: startIdx)
            let len = utf16.distance(from: startIdx, to: endIdx)
            out.append(NSRange(location: startOff, length: len))
            lastIdx = endIdx
            lastUTF16Offset = startOff + len
        }
        return out
    }

    static func placeholderIndices(in text: String, maxIndex: Int) -> Set<Int> {
        guard containsTwoBytes(text.utf8, 0x7B, 0x7B) else { return [] }
        var out: Set<Int> = []
        forEachPlaceholderUTF8(in: text, maxIndex: maxIndex) { _, _, n in
            out.insert(n)
        }
        return out
    }

    /// Returns true iff every expected placeholder index appears exactly once in `output` and no
    /// unexpected placeholder index in `1...maxIndex` was hallucinated.
    static func preservesPlaceholders(_ output: String, expected: Set<Int>, maxIndex: Int) -> Bool {
        guard maxIndex > 0 else { return true }
        if !containsTwoBytes(output.utf8, 0x7B, 0x7B) {
            return expected.isEmpty
        }
        var counts: [Int: Int] = [:]
        counts.reserveCapacity(expected.count)
        var unexpected = false
        forEachPlaceholderUTF8(in: output, maxIndex: maxIndex) { _, _, n in
            if !expected.contains(n) {
                unexpected = true
            } else {
                counts[n, default: 0] += 1
            }
        }
        if unexpected { return false }
        for index in expected where counts[index] != 1 {
            return false
        }
        return true
    }

    private static func substitute(
        _ input: String, originals: [String], maxIndex: Int, allowed: Set<Int>?
    ) -> String {
        guard containsTwoBytes(input.utf8, 0x7B, 0x7B) else { return input }
        var rebuilt = ""
        var copyStart = input.startIndex
        var didSubstitute = false
        forEachPlaceholderUTF8(in: input, maxIndex: maxIndex) { startIdx, endIdx, n in
            guard allowed == nil || allowed!.contains(n) else { return }
            if !didSubstitute {
                rebuilt.reserveCapacity(input.utf8.count)
                didSubstitute = true
            }
            rebuilt += input[copyStart ..< startIdx]
            rebuilt += originals[n - 1]
            copyStart = endIdx
        }
        if !didSubstitute { return input }
        rebuilt += input[copyStart...]
        return rebuilt
    }

    private static func isOurPlaceholder(_ s: String, count: Int) -> Bool {
        guard s.hasPrefix("{{"), s.hasSuffix("}}"), let n = Int(s.dropFirst(2).dropLast(2)) else { return false }
        return n >= 1 && n <= count
    }
}
