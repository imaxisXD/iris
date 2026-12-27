import Foundation

/// Per-model configuration for Hybrid Edit-only Fix (`✓` clean sentinel + `§k` chunk edits).
///
/// Calibration constants (`deltaSingle`, `deltaMulti`) and tokenizer IDs are model-specific
/// and populated from held-out two-axis calibration on the shipped quantized artifacts.
public struct EditFixConfig: Equatable, Sendable {
    /// Single-token ID for `"✓"` (`169361` on Qwen 3.5).
    public let checkTokenId: Int
    /// Single-token ID for `"§"` (`17317` on Qwen 3.5).
    public let sectionTokenId: Int
    /// Every other vocab token containing `✓`, `✔`, or `✅` (e.g. `" ✓"` `50615`), always hard-banned
    /// so a penalized `✓` cannot slip through a whitespace/emoji alias.
    public let checkAliasTokenIds: [Int]
    /// Every other vocab token containing `§` (e.g. `" §"` `16137` on Qwen 3.5), hard-banned whenever
    /// `suppressSection` is enabled (unmarked 1-chunk, `>20`-chunk, and Attempt-2 fallback).
    public let sectionAliasTokenIds: [Int]
    /// Signed greedy margin applied as `logit_bias[✓] = -deltaSingle` on 1-chunk Fix drafts.
    public let deltaSingle: Float
    /// Signed greedy margin applied as `logit_bias[✓] = -deltaMulti` on `>=2`-chunk Fix drafts.
    public let deltaMulti: Float
    /// The add-on this push was tested with; nil: the model as it is.
    public let addon: FixAddon?

    public init(
        checkTokenId: Int,
        sectionTokenId: Int,
        checkAliasTokenIds: [Int],
        sectionAliasTokenIds: [Int] = [],
        deltaSingle: Float,
        deltaMulti: Float,
        addon: FixAddon? = nil
    ) {
        self.checkTokenId = checkTokenId
        self.sectionTokenId = sectionTokenId
        self.checkAliasTokenIds = checkAliasTokenIds
        self.sectionAliasTokenIds = sectionAliasTokenIds
        self.deltaSingle = deltaSingle
        self.deltaMulti = deltaMulti
        self.addon = addon
    }

    /// Logit biases applied on every decode step for a Fix attempt.
    /// - `suppressCheck`: hard-bans `✓` (used on user Retry and Attempt-2 fallback).
    /// - `suppressSection`: hard-bans `§` and all `sectionAliasTokenIds` (used on unmarked Fix
    ///   attempts and Attempt-2 fallback).
    public func logitBiases(
        marked: Bool,
        suppressCheck: Bool = false,
        suppressSection: Bool = false
    ) -> [(Int, Float)] {
        var biases: [(Int, Float)] = []
        biases.reserveCapacity(checkAliasTokenIds.count + sectionAliasTokenIds.count + 2)
        let checkBias: Float = suppressCheck ? -100.0 : -(marked ? deltaMulti : deltaSingle)
        if checkBias != 0 {
            biases.append((checkTokenId, checkBias))
        }
        for alias in checkAliasTokenIds {
            biases.append((alias, -100.0))
        }
        if suppressSection {
            biases.append((sectionTokenId, -100.0))
            for alias in sectionAliasTokenIds {
                biases.append((alias, -100.0))
            }
        }
        return biases
    }

    /// Calibrated v0.8.0 Qwen 3.5 2B (`Fast`) Edit-only Fix configuration (Q6_K GGUF & 4-bit MLX).
    /// Held-out calibration: `0/178` (0.0%) false-clean across single+multi; 5 check + 5 section aliases banned.
    public static let qwen35Fast = EditFixConfig(
        checkTokenId: 169361,
        sectionTokenId: 17317,
        checkAliasTokenIds: [50615, 55242, 71723, 169286, 189551],
        sectionAliasTokenIds: [16137, 62159, 78335, 93441, 241244],
        deltaSingle: 5.0,
        deltaMulti: 4.0
    )

    /// Calibrated v0.8.0 Qwen 3.5 0.8B (`Tiny`) Edit-only Fix configuration (Q5_K GGUF & 4-bit MLX).
    /// Held-out calibration: `0/85` (0.0%) single-chunk false-clean, `0.0-1.1%` multi-chunk false-clean.
    public static let qwen35Tiny = EditFixConfig(
        checkTokenId: 169361,
        sectionTokenId: 17317,
        checkAliasTokenIds: [50615, 55242, 71723, 169286, 189551],
        sectionAliasTokenIds: [16137, 62159, 78335, 93441, 241244],
        deltaSingle: 4.0,
        deltaMulti: 2.5
    )

    /// Calibrated v0.8.0 Gemma 4 E4B (`Best`) Edit-only Fix configuration (Q4_K_M GGUF & 4-bit MLX).
    /// Held-out calibration (identical across `f16` & `q8_0` KV): `0/93` (0.0%) multi-chunk false-clean,
    /// `100.0%` multi-chunk dirty detect, `0/25` (0.0%) single-chunk gratuitous edits; 6 check + 4 section aliases banned.
    public static let gemma4Best = EditFixConfig(
        checkTokenId: 240721,
        sectionTokenId: 237630,
        checkAliasTokenIds: [71201, 92646, 113452, 132479, 240273, 240732],
        sectionAliasTokenIds: [7215, 41095, 67760, 103868],
        deltaSingle: 5.0,
        deltaMulti: 4.0
    )
}

/// Which Fix wire protocol a model understands. v0.7.0 models and Gemma (`Best`/`Lighter`) use
/// `.plain`; v0.8.0 Qwen `Tiny` and `Fast` opt into `.hybridEdit`.
public enum FixProtocol: Equatable, Sendable {
    case plain
    case hybridEdit(EditFixConfig)

    public var editConfig: EditFixConfig? {
        if case .hybridEdit(let cfg) = self { return cfg }
        return nil
    }
}

/// One lossless span of a draft: `chunks.map { $0.lead + $0.core + $0.trail }.joined() == original`.
/// `core` never starts or ends with ASCII space/tab and never contains `\r` or `\n`.
public struct FixChunk: Equatable, Sendable {
    public let lead: String
    public let core: String
    public let trail: String

    public init(lead: String, core: String, trail: String) {
        self.lead = lead
        self.core = core
        self.trail = trail
    }
}

/// One contiguous, lossless window of `FixChunk`s suitable for an in-distribution Hybrid Edit-only
/// Fix pass (`§1..§n` + `✓`). `windows.map(\.raw).joined() == original`.
public struct FixWindow: Equatable, Sendable {
    public let chunks: [FixChunk]
    /// Exact original text covered by this window (`FixChunker.reconstruct(chunks)`).
    public let raw: String

    public init(chunks: [FixChunk]) {
        self.chunks = chunks
        self.raw = FixChunker.reconstruct(chunks)
    }

    init(chunks: [FixChunk], raw: String) {
        self.chunks = chunks
        self.raw = raw
    }
}

/// Deterministic lossless sentence/line chunker matching Python `build_c1_dataset.split_chunks_v2`
/// byte-for-byte across macOS and Windows (verified by 100 shared golden fixtures).
public enum FixChunker {
    public static let maxChunks = 20
    public static let minChunkScalars = 8

    private static let abbreviations: Set<String> = [
        "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "shri", "smt",
        "vs", "etc", "st", "rd", "no", "rs", "pvt", "ltd", "inc",
        "dept", "ext", "approx", "e.g", "i.e",
    ]

    fileprivate static func isTerminator(_ u: UnicodeScalar) -> Bool {
        switch u.value {
        case 0x002E, // .
             0x0021, // !
             0x003F, // ?
             0x0964, // । Devanagari danda
             0x0965, // ॥ Devanagari double danda
             0x2026: // … ellipsis
            return true
        default:
            return false
        }
    }

    fileprivate static func isCloser(_ u: UnicodeScalar) -> Bool {
        switch u.value {
        case 0x0022, // "
             0x0027, // '
             0x0029, // )
             0x005D, // ]
             0x007D, // }
             0x201D, // ”
             0x2019: // ’
            return true
        default:
            return false
        }
    }

    private static func isASCIIAlpha(_ u: UnicodeScalar) -> Bool {
        (u.value >= 65 && u.value <= 90) || (u.value >= 97 && u.value <= 122)
    }

    private static func isSpaceOrTab(_ u: UnicodeScalar) -> Bool {
        u.value == 0x20 || u.value == 0x09
    }

    private static func stringFromScalars(_ scalars: [UnicodeScalar], _ range: Range<Int>) -> String {
        var view = String.UnicodeScalarView()
        view.reserveCapacity(range.count)
        for idx in range { view.append(scalars[idx]) }
        return String(view)
    }

    private static func trimmedScalarCount(_ scalars: [UnicodeScalar], _ range: Range<Int>) -> Int {
        var lo = range.lowerBound
        var hi = range.upperBound
        while lo < hi && isSpaceOrTab(scalars[lo]) { lo += 1 }
        while hi > lo && isSpaceOrTab(scalars[hi - 1]) { hi -= 1 }
        return hi - lo
    }

    /// Splits `text` into lossless sentence/line chunks without applying step 4's `maxChunks` merge cap.
    public static func splitRaw(_ text: String) -> [FixChunk] {
        let scalars = Array(text.unicodeScalars)
        guard !scalars.isEmpty else { return [FixChunk(lead: "", core: "", trail: "")] }

        // 1) Split into physical lines keeping exact \r\n or \n endings.
        var lines: [(body: Range<Int>, nl: Range<Int>)] = []
        var pos = 0
        let n = scalars.count
        while pos < n {
            let bodyStart = pos
            while pos < n && scalars[pos].value != 0x0D && scalars[pos].value != 0x0A {
                pos += 1
            }
            let bodyEnd = pos
            let nlStart = pos
            if pos < n {
                if scalars[pos].value == 0x0D && pos + 1 < n && scalars[pos + 1].value == 0x0A {
                    pos += 2
                } else {
                    pos += 1
                }
            }
            lines.append((bodyStart..<bodyEnd, nlStart..<pos))
        }

        // 2) Within each line, split at sentence boundaries.
        var raw: [(body: String, sep: String)] = []
        for (bodyRange, nlRange) in lines {
            var start = bodyRange.lowerBound
            var i = start
            let end = bodyRange.upperBound
            while i < end {
                let ch = scalars[i]
                if isTerminator(ch) {
                    var j = i
                    while j + 1 < end && isTerminator(scalars[j + 1]) { j += 1 }
                    while j + 1 < end && isCloser(scalars[j + 1]) { j += 1 }
                    var k = j + 1
                    while k < end && isSpaceOrTab(scalars[k]) { k += 1 }
                    if k > j + 1 && k < end {
                        var isAbbrev = false
                        if ch.value == 0x002E && j == i {
                            var wStart = i - 1
                            while wStart >= start && (isASCIIAlpha(scalars[wStart]) || scalars[wStart].value == 0x002E) {
                                wStart -= 1
                            }
                            let word = stringFromScalars(scalars, (wStart + 1)..<i).lowercased()
                            if abbreviations.contains(word) {
                                isAbbrev = true
                            } else if word.unicodeScalars.count == 1, let first = word.unicodeScalars.first, isASCIIAlpha(first) {
                                isAbbrev = true
                            }
                        }
                        if !isAbbrev && trimmedScalarCount(scalars, start..<(j + 1)) >= minChunkScalars {
                            raw.append((
                                stringFromScalars(scalars, start..<(j + 1)),
                                stringFromScalars(scalars, (j + 1)..<k)
                            ))
                            start = k
                            i = k
                            continue
                        }
                    }
                }
                i += 1
            }
            raw.append((
                stringFromScalars(scalars, start..<end),
                stringFromScalars(scalars, nlRange)
            ))
        }

        // 3) Normalize into (lead, core, trail) with trimmed core; fold blank-only lines into adjacent sep.
        var chunks: [FixChunk] = []
        var pendingLead = ""
        for (bodyPart, sep) in raw {
            let bs = Array(bodyPart.unicodeScalars)
            var li = 0
            while li < bs.count && isSpaceOrTab(bs[li]) { li += 1 }
            let lead = stringFromScalars(bs, 0..<li)
            var ti = bs.count
            while ti > li && isSpaceOrTab(bs[ti - 1]) { ti -= 1 }
            let core = stringFromScalars(bs, li..<ti)
            let trail = stringFromScalars(bs, ti..<bs.count) + sep
            if core.isEmpty {
                if !chunks.isEmpty {
                    let last = chunks[chunks.count - 1]
                    chunks[chunks.count - 1] = FixChunk(lead: last.lead, core: last.core, trail: last.trail + lead + trail)
                } else {
                    pendingLead += lead + trail
                }
            } else {
                chunks.append(FixChunk(lead: pendingLead + lead, core: core, trail: trail))
                pendingLead = ""
            }
        }
        if chunks.isEmpty {
            return [FixChunk(lead: "", core: "", trail: text)]
        }
        if !pendingLead.isEmpty {
            let last = chunks[chunks.count - 1]
            chunks[chunks.count - 1] = FixChunk(lead: last.lead, core: last.core, trail: last.trail + pendingLead)
        }
        return chunks
    }

    public static func split(_ text: String, maxChunks: Int = Self.maxChunks) -> [FixChunk] {
        var chunks = splitRaw(text)

        // 4) Cap to maxChunks by merging shortest same-line adjacent pairs (never putting \n in core).
        while chunks.count > maxChunks {
            var bestIdx: Int?
            var bestLen = Int.max
            for idx in 0..<(chunks.count - 1) {
                let t = chunks[idx].trail
                if t.unicodeScalars.contains(where: { $0.value == 0x0A || $0.value == 0x0D }) {
                    continue
                }
                let combinedLen = chunks[idx].core.unicodeScalars.count + chunks[idx + 1].core.unicodeScalars.count
                if combinedLen < bestLen {
                    bestLen = combinedLen
                    bestIdx = idx
                }
            }
            guard let idx = bestIdx else { break }
            let a = chunks[idx]
            let b = chunks[idx + 1]
            let merged = FixChunk(lead: a.lead, core: a.core + a.trail + b.lead + b.core, trail: b.trail)
            chunks.replaceSubrange(idx...(idx + 1), with: [merged])
        }

        return chunks
    }

    /// Partitions a large draft into contiguous paragraph/line-aligned windows (`<= maxChunks`,
    /// `<= maxChars` when possible) so every window stays inside the trained `§1..§20` + `✓`
    /// Edit-only Fix regime while guaranteeing `windows.map(\.raw).joined() == text`.
    public static func splitWindows(
        _ text: String,
        maxChunks: Int = 14,
        maxChars: Int = 1500
    ) -> [FixWindow] {
        let cap = max(2, min(maxChunks, Self.maxChunks))
        let charCap = max(200, maxChars)
        let mergeTailCap = min(Self.maxChunks, max(cap + 2, 16))
        let rawChunks = splitRaw(text)
        if rawChunks.count <= cap && text.count <= charCap {
            return [FixWindow(chunks: rawChunks, raw: text)]
        }

        let chunkLens = rawChunks.map { $0.lead.count + $0.core.count + $0.trail.count }
        var groups: [[FixChunk]] = []
        var start = 0
        while start < rawChunks.count {
            var end = start
            var accChars = 0
            while end < rawChunks.count && (end - start) < cap {
                let nextChars = accChars + chunkLens[end]
                if end > start && nextChars > charCap {
                    break
                }
                accChars = nextChars
                end += 1
            }
            // Prefer splitting at a paragraph break (\n\n) or line break (\n) in the second half.
            if end < rawChunks.count && (end - start) >= 3 {
                let minSplit = start + max(2, (end - start) / 2)
                var chosen: Int?
                for i in stride(from: end, through: minSplit, by: -1) {
                    if hasParagraphBreak(rawChunks[i - 1].trail) {
                        chosen = i
                        break
                    }
                }
                if chosen == nil {
                    for i in stride(from: end, through: minSplit, by: -1) {
                        if hasLineBreak(rawChunks[i - 1].trail) {
                            chosen = i
                            break
                        }
                    }
                }
                if let best = chosen {
                    end = best
                }
            }
            groups.append(Array(rawChunks[start..<end]))
            start = end
        }

        // Merge a tiny 1-chunk tail into the previous window (staying <= mergeTailCap), or borrow
        // one chunk from the previous window so the tail remains in marked `§1..§n` mode.
        if groups.count >= 2 && groups[groups.count - 1].count == 1 {
            let prevIdx = groups.count - 2
            if groups[prevIdx].count + 1 <= mergeTailCap {
                groups[prevIdx].append(groups[groups.count - 1][0])
                groups.removeLast()
            } else if groups[prevIdx].count >= 3 {
                let borrowed = groups[prevIdx].removeLast()
                groups[groups.count - 1].insert(borrowed, at: 0)
            }
        }

        return groups.map { FixWindow(chunks: $0) }
    }

    private static func hasLineBreak(_ s: String) -> Bool {
        s.utf8.contains { $0 == 0x0A || $0 == 0x0D }
    }

    private static func hasParagraphBreak(_ s: String) -> Bool {
        let bytes = Array(s.utf8)
        var breaks = 0
        var i = 0
        while i < bytes.count {
            if bytes[i] == 0x0D {
                breaks += 1
                if i + 1 < bytes.count && bytes[i + 1] == 0x0A { i += 2 } else { i += 1 }
            } else if bytes[i] == 0x0A {
                breaks += 1
                i += 1
            } else {
                i += 1
            }
            if breaks >= 2 { return true }
        }
        return false
    }

    public static func formatMarkedInput(_ chunks: [FixChunk]) -> String {
        var out = "<message>\n"
        for (i, chunk) in chunks.enumerated() {
            if i > 0 {
                let pt = chunks[i - 1].trail
                out += hasParagraphBreak(pt) ? "\n\n" : "\n"
            }
            out += "§\(i + 1) \(chunk.core)"
        }
        out += "\n</message>"
        return out
    }

    public static func reconstruct(_ chunks: [FixChunk]) -> String {
        chunks.map { $0.lead + $0.core + $0.trail }.joined()
    }
}

/// Tells which part a corrected text belongs to, since the model can write one part's text under
/// another part's number. It happens in a list under a heading, where the model's "§7" and the
/// writer's "7." are different lines: one line would go, and its neighbour stand there twice.
///
/// Careful on purpose: a text only leaves the part it was written for when another part fits it
/// clearly better. A short or badly spelled line, items that look alike and the same item twice
/// all keep their fix.
enum FixPartMatch {
    /// How much of the text the other part has to have...
    static let closeEnough = 0.75
    /// ...and by how much it has to beat the part the text was written for.
    static let clearlyCloser = 0.4
    /// "thx" to "Thanks" shares next to nothing, so the same word further down proves nothing.
    static let shortest = 5
    /// The start of a line tells it from the others, and keeps a long one quick to compare.
    static let read = 300

    /// The part `text`, written for part `k`, belongs to (both from 1), and how it reads there: under
    /// the writer's own number. Nil when it isn't part `k`'s and nothing says whose it is.
    static func home(of text: String, writtenFor k: Int, in chunks: [FixChunk]) -> (part: Int, text: String)? {
        let new = Line(text), own = Line(chunks[k - 1].core)
        let kept = likeness(new.letters, own.letters)
        if kept <= 1 - clearlyCloser, !new.letters.isEmpty {
            var best: (part: Int, line: Line, likeness: Double)?
            // Its neighbours below first: that's where a slip in the counting lands.
            for j in Array(k..<chunks.count) + Array(0..<(k - 1)) {
                let line = Line(chunks[j].core), other = likeness(new.letters, line.letters, atLeast: closeEnough)
                guard other >= closeEnough, other - kept >= clearlyCloser, other > best?.likeness ?? 0,
                      other < 1 || own.letters.count > shortest else { continue }
                best = (j + 1, line, other)
            }
            if let best { return (best.part, best.line.mark + new.rest) }
        }
        // "7." that became the "8." of another line. A list the writer misnumbered may be put right.
        if let was = own.number, let now = new.number, was != now {
            let numbers = chunks.map { Line($0.core).number }
            if numbers.contains(now), numbers.filter({ $0 == was }).count == 1 {
                return kept > 1 - clearlyCloser ? (k, own.mark + new.rest) : nil
            }
        }
        return (k, text)
    }

    struct Line {
        /// What stands in front, as the writer typed it: "7. ", "(7) ", "- ", or nothing.
        let mark: String
        /// The writer's own number in it.
        let number: Int?
        /// The text after it.
        let rest: String
        /// That text as far as it's read, without case, spaces and marks.
        let letters: [Unicode.Scalar]

        init(_ text: String) {
            let all = Substring(text).unicodeScalars
            var after = all
            if after.first == "(" { after.removeFirst() }
            var value = 0, digits = 0
            while digits < 4, let first = after.first, let digit = Character(first).wholeNumberValue, digit < 10 {
                value = value * 10 + digit
                digits += 1
                after.removeFirst()
            }
            // "7." and "7)", not "7.5", "7:30" or "7 eggs".
            let end = after.popFirst()
            let isNumber = digits > 0 && (end == "." || end == ")")
                && after.first.map { Character($0).wholeNumberValue == nil } ?? true
            number = isNumber ? value : nil
            if !isNumber { after = all.drop { "-*•·・–".unicodeScalars.contains($0) } }
            if isNumber || after.startIndex > all.startIndex {
                after = after.drop { $0.properties.isWhitespace }
            }
            mark = String(all[..<after.startIndex])
            rest = String(after)
            letters = String(after.prefix(FixPartMatch.read)).lowercased().unicodeScalars
                .filter(CharacterSet.alphanumerics.contains)
        }
    }

    /// The share of the longer one that stays when letters are added, dropped, changed or swapped:
    /// 1 for the same letters, 0 for nothing in common, and 0 when it can't reach `atLeast`.
    static func likeness(_ a: [Unicode.Scalar], _ b: [Unicode.Scalar], atLeast: Double = 0) -> Double {
        let longest = max(a.count, b.count)
        guard longest > 0 else { return 1 }
        guard Double(min(a.count, b.count)) >= atLeast * Double(longest) else { return 0 }
        var from = 0, endA = a.count, endB = b.count
        while from < endA, from < endB, a[from] == b[from] { from += 1 }
        while endA > from, endB > from, a[endA - 1] == b[endB - 1] {
            endA -= 1
            endB -= 1
        }
        let n = endA - from, m = endB - from
        guard n > 0, m > 0 else { return 1 - Double(max(n, m)) / Double(longest) }
        var before = [Int](repeating: 0, count: m + 1), last = Array(0...m), row = before
        for i in 1...n {
            row[0] = i
            for j in 1...m {
                let x = a[from + i - 1], y = b[from + j - 1]
                var best = min(last[j] + 1, row[j - 1] + 1, last[j - 1] + (x == y ? 0 : 1))
                if i > 1, j > 1, x == b[from + j - 2], a[from + i - 2] == y {
                    best = min(best, before[j - 2] + 1)
                }
                row[j] = best
            }
            (before, last, row) = (last, row, before)
        }
        return 1 - Double(last[m]) / Double(longest)
    }
}

/// Incremental parser for Hybrid Edit-only Fix streams (`✓`, 1-chunk plain text, or `§k <text>` lines).
///
/// Enforces every safety invariant from the 3-way review:
/// - Stops immediately when Token 0 is `✓` (without waiting for EOS).
/// - Commits `§k` chunks ONLY on newline or clean EOS (discarding truncated lines at max_tokens).
/// - Requires strictly increasing `1 <= k <= chunks.count` (aborts immediately on duplicate/decreasing `k`
///   or non-`§` prose without waiting for `\n`).
/// - Rejects empty replacements, stray `§`/`✓` in replacements, or silent deletion of a sentence.
/// - Drops no-op lines (`newCore == "✓"` or unchanged) cleanly.
/// - Puts a text written under another part's number where it belongs (`FixPartMatch`).
/// - Checks cross-chunk sentence-terminator shifts affecting untouched same-line `k+1` (CRLF-safe).
public struct FixEditStreamParser: Sendable {
    public enum Outcome: Equatable, Sendable {
        case clean
        case edited(String, changedChunks: Int)
        case malformed
    }

    public let original: String
    public let chunks: [FixChunk]
    public let marked: Bool

    private var raw = ""
    private var updatedChunks: [FixChunk]
    private var editedIndices: Set<Int> = []
    private var lastCommittedK = 0
    private var processedUTF8Offset = 0
    private var pendingHeaderValidated = false
    private var leadingWSUTF8Offset = 0
    private var leadingWSLocked = false
    private var isSectionZeroMode = false
    private var singleModeConfirmed = false
    private var unmarkedPrefixTrimUTF8Offset: Int? = nil
    private var unmarkedHasProtocolMarker = false

    public private(set) var shouldStopImmediately = false
    public private(set) var shouldAbort = false
    public var isSectionZero: Bool { isSectionZeroMode }
    public var rawUTF8Count: Int { raw.utf8.count }
    /// What the model wrote so far, part numbers and all.
    var written: String { raw }

    public init(original: String, chunks: [FixChunk], marked: Bool) {
        self.original = original
        self.chunks = chunks
        self.marked = marked
        self.updatedChunks = chunks
    }

    private static func trimLeadingWS(_ s: String) -> Substring {
        var idx = s.unicodeScalars.startIndex
        let end = s.unicodeScalars.endIndex
        while idx < end {
            let v = s.unicodeScalars[idx].value
            if v == 0x20 || v == 0x09 || v == 0x0A || v == 0x0D {
                idx = s.unicodeScalars.index(after: idx)
            } else {
                break
            }
        }
        return s[idx...]
    }

    private static func isSectionZeroPrefix(_ s: Substring) -> Bool {
        var it = s.unicodeScalars.makeIterator()
        guard it.next()?.value == 0x00A7, it.next()?.value == 0x0030, let third = it.next()?.value else {
            return false
        }
        return third == 0x20 || third == 0x0A || third == 0x0D
    }

    /// True if `s` contains any unmasked Edit-Fix protocol sentinel (`✓` or `§`).
    public static func containsProtocolMarker(_ s: String) -> Bool {
        s.unicodeScalars.contains { $0.value == 0x2713 || $0.value == 0x00A7 }
    }

    /// Consumes a streamed text delta without eagerly constructing the display partial string.
    /// Returns `true` when `currentPartial()` can yield an updated display string.
    public mutating func ingest(_ piece: String) -> Bool {
        if shouldAbort { return false }
        if shouldStopImmediately {
            // Extra non-whitespace tokens after Token-0 `✓` make the stream malformed, matching
            // single-chunk `append("✓ extra")` so parsing is invariant to token split boundaries.
            if !piece.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                raw += piece
                shouldStopImmediately = false
                shouldAbort = true
            }
            return false
        }
        raw += piece

        // Once "§k " is valid, appending to its body cannot change the header. Check just
        // the new scalars until a newline commits the line (including split CR/LF pairs).
        if pendingHeaderValidated {
            if !piece.utf8.contains(0x0A) {
                if piece.unicodeScalars.contains("§") { shouldAbort = true }
                return false
            }
            pendingHeaderValidated = false
        }

        // Advance past leading ASCII whitespace once (O(1) amortized instead of rescanning from byte 0).
        if !leadingWSLocked {
            let utf8 = raw.utf8
            var idx = utf8.index(utf8.startIndex, offsetBy: leadingWSUTF8Offset)
            while idx < utf8.endIndex {
                let b = utf8[idx]
                if b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D {
                    idx = utf8.index(after: idx)
                } else {
                    leadingWSLocked = true
                    break
                }
            }
            leadingWSUTF8Offset = utf8.distance(from: utf8.startIndex, to: idx)
            if !leadingWSLocked { return false }
        }
        let trimmedStartIdx = raw.utf8.index(raw.utf8.startIndex, offsetBy: leadingWSUTF8Offset)
        let trimmedStart = raw[trimmedStartIdx...]

        // Token-0 clean sentinel detection: stop immediately without waiting for EOS.
        if trimmedStart.unicodeScalars.first?.value == 0x2713 {
            let afterCheck = trimmedStart.unicodeScalars.index(after: trimmedStart.unicodeScalars.startIndex)
            let restEmpty = trimmedStart.unicodeScalars[afterCheck...].allSatisfy {
                let v = $0.value
                return v == 0x20 || v == 0x09 || v == 0x0A || v == 0x0D
            }
            if restEmpty {
                shouldStopImmediately = true
                return false
            }
            if marked {
                shouldAbort = true
                return false
            }
        }

        if !marked {
            // Unmarked 1-chunk (or plain fallback): wait until we know it doesn't start with ✓ or §0/§1.
            if !singleModeConfirmed {
                if trimmedStart.unicodeScalars.first?.value == 0x00A7 && trimmedStart.unicodeScalars.count < 3 {
                    return false
                }
                singleModeConfirmed = true
                let prefixStripped = Self.stripUnmarkedPrefix(String(trimmedStart), chunkCount: chunks.count)
                let delta = trimmedStart.utf8.count - prefixStripped.utf8.count
                unmarkedPrefixTrimUTF8Offset = leadingWSUTF8Offset + max(0, delta)
                unmarkedHasProtocolMarker = Self.containsProtocolMarker(prefixStripped)
                return !prefixStripped.isEmpty && !unmarkedHasProtocolMarker
            }
            if !unmarkedHasProtocolMarker && Self.containsProtocolMarker(piece) {
                unmarkedHasProtocolMarker = true
            }
            if unmarkedHasProtocolMarker { return false }
            let startOff = unmarkedPrefixTrimUTF8Offset ?? leadingWSUTF8Offset
            return startOff < raw.utf8.count
        }

        // Marked >=2-chunk mode: check for rare §0 escape prefix on line 1.
        if lastCommittedK == 0 && !isSectionZeroMode {
            if trimmedStart.unicodeScalars.first?.value == 0x00A7 && trimmedStart.unicodeScalars.count < 3 {
                return false
            }
            if Self.isSectionZeroPrefix(trimmedStart) {
                isSectionZeroMode = true
            }
        }

        if isSectionZeroMode {
            return true
        }

        // Process only complete `\n`-terminated lines using UTF-8 offsets (immune to Swift's `\r\n`
        // grapheme-cluster behavior and O(1) per delta).
        var changed = false
        let utf8 = raw.utf8
        while processedUTF8Offset < utf8.count {
            let startIdx = utf8.index(utf8.startIndex, offsetBy: processedUTF8Offset)
            guard let nlIdx = utf8[startIdx...].firstIndex(of: 0x0A) else { break }
            var endIdx = nlIdx
            if endIdx > startIdx, utf8[utf8.index(before: endIdx)] == 0x0D {
                endIdx = utf8.index(before: endIdx)
            }
            let line = String(decoding: utf8[startIdx..<endIdx], as: UTF8.self)
            processedUTF8Offset = utf8.distance(from: utf8.startIndex, to: utf8.index(after: nlIdx))
            if !processMarkedLine(line) {
                shouldAbort = true
                return false
            }
            changed = true
        }

        // Fail fast on the incomplete current line if its prefix is already malformed (plain prose
        // without `§`, non-digit after `§`, duplicate/decreasing/out-of-range `§k `, or stray `§`).
        if processedUTF8Offset < utf8.count {
            let startIdx = utf8.index(utf8.startIndex, offsetBy: processedUTF8Offset)
            let pending = String(decoding: utf8[startIdx...], as: UTF8.self)
            if isMalformedPendingMarkedLine(pending) {
                shouldAbort = true
                return false
            }
        }

        return changed
    }

    /// Builds the current displayable partial document on demand (deferred so throttled tokens
    /// never allocate discarded copies of `raw` or reconstruct all chunks needlessly).
    public func currentPartial() -> String? {
        if shouldAbort || shouldStopImmediately || !leadingWSLocked { return nil }
        if !marked {
            guard singleModeConfirmed, !unmarkedHasProtocolMarker else { return nil }
            let startOff = unmarkedPrefixTrimUTF8Offset ?? leadingWSUTF8Offset
            guard startOff < raw.utf8.count else { return nil }
            let display = startOff == 0
                ? raw
                : String(raw[raw.utf8.index(raw.utf8.startIndex, offsetBy: startOff)...])
            return display.isEmpty ? nil : display
        }
        if isSectionZeroMode {
            let body = Self.stripSectionZeroPrefix(raw)
            if body.isEmpty || Self.containsProtocolMarker(body) { return nil }
            return body
        }
        return FixChunker.reconstruct(updatedChunks)
    }

    /// Consumes a streamed text delta and returns an updated partial document when safe to display.
    /// Returns `nil` while waiting on Token 0 or an incomplete `§k` line so raw markers never flash.
    public mutating func append(_ piece: String) -> String? {
        guard ingest(piece) else { return nil }
        return currentPartial()
    }

    private mutating func isMalformedPendingMarkedLine(_ pending: String) -> Bool {
        let trimmed = Self.trimLeadingWS(pending)
        guard let first = trimmed.unicodeScalars.first else { return false }
        // Every non-empty marked line must start with `§` (Token-0 `✓` was handled above).
        guard first.value == 0x00A7 else { return true }

        let afterSec = trimmed.unicodeScalars.dropFirst()
        guard let firstAfter = afterSec.first else { return false } // Just "§" so far; wait for digit.
        guard firstAfter.value >= 48 && firstAfter.value <= 57 else { return true }

        var idx = afterSec.startIndex
        while idx < afterSec.endIndex {
            let v = afterSec[idx].value
            if v >= 48 && v <= 57 {
                idx = afterSec.index(after: idx)
            } else {
                break
            }
        }
        // Still reading digits (e.g. "§1" might become "§12"); wait for delimiter.
        if idx == afterSec.endIndex { return false }

        let delim = afterSec[idx].value
        guard delim == 0x20 else { return true } // Require space delimiter after digits.
        let digitsStr = String(afterSec[..<idx])
        guard let k = Int(digitsStr),
              k > lastCommittedK,
              k >= 1 && k <= chunks.count
        else { return true }

        let bodyAfterSpace = afterSec[afterSec.index(after: idx)...]
        if bodyAfterSpace.contains(where: { $0.value == 0x00A7 }) {
            return true
        }
        pendingHeaderValidated = true
        return false
    }

    /// Finalizes the stream once generation completes. If `wasTruncated` is true (hit `max_tokens`),
    /// unmarked/`§0` outputs are rejected as malformed and any incomplete trailing `§k` line is
    /// discarded rather than silently deleting the end of a sentence.
    public mutating func finish(wasTruncated: Bool = false) -> Outcome {
        if shouldAbort { return .malformed }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return .malformed }
        if trimmed == "✓" { return .clean }

        if !marked {
            if wasTruncated { return .malformed }
            let cleaned = Self.stripUnmarkedPrefix(trimmed, chunkCount: chunks.count)
            if cleaned.isEmpty { return .malformed }
            if cleaned == "✓" { return .clean }
            if Self.containsProtocolMarker(cleaned) {
                let unwrapped = Rewriter.answer(in: cleaned, mode: .fix, draft: original)
                if unwrapped == "✓" { return .clean }
                return .malformed
            }
            return .edited(cleaned, changedChunks: cleaned == original ? 0 : 1)
        }

        if isSectionZeroMode || Self.isSectionZeroPrefix(Self.trimLeadingWS(trimmed)) {
            if wasTruncated { return .malformed }
            let body = Self.stripSectionZeroPrefix(trimmed)
            if body.isEmpty || Self.containsProtocolMarker(body) { return .malformed }
            return .edited(body, changedChunks: body == original ? 0 : chunks.count)
        }

        // Process final trailing line if stream ended cleanly (not truncated at max_tokens).
        let utf8 = raw.utf8
        if processedUTF8Offset < utf8.count {
            let startIdx = utf8.index(utf8.startIndex, offsetBy: processedUTF8Offset)
            let remainder = String(decoding: utf8[startIdx...], as: UTF8.self)
            if !remainder.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                if wasTruncated {
                    // Discard incomplete truncated line rather than corrupting the sentence.
                    if editedIndices.isEmpty { return .malformed }
                } else if !processMarkedLine(remainder) {
                    return .malformed
                }
            }
        }

        // Guard: if a marked edit changed whether chunk k ends with a sentence terminator while
        // same-line chunk k+1 was untouched and capitalization mismatches, fall back to plain Fix.
        if hasUnsafeBoundaryShift() {
            return .malformed
        }

        let merged = FixChunker.reconstruct(updatedChunks)
        return .edited(merged, changedChunks: editedIndices.count)
    }

    private mutating func processMarkedLine(_ rawLine: String) -> Bool {
        let strippedScalars = rawLine.unicodeScalars.filter { $0.value != 0x0D }
        let line = String(Self.trimLeadingWS(String(String.UnicodeScalarView(strippedScalars))))
        if line.isEmpty { return true }
        guard line.unicodeScalars.first?.value == 0x00A7 else { return false }

        let afterSec = line.unicodeScalars.dropFirst()
        var digitEnd = afterSec.startIndex
        while digitEnd < afterSec.endIndex {
            let v = afterSec[digitEnd].value
            if v >= 48 && v <= 57 {
                digitEnd = afterSec.index(after: digitEnd)
            } else {
                break
            }
        }
        guard digitEnd > afterSec.startIndex,
              let k = Int(String(afterSec[..<digitEnd])),
              k > lastCommittedK,
              k >= 1 && k <= chunks.count
        else { return false }

        // Require exactly one space delimiter after digits (reject malformed "§2foo").
        guard digitEnd < afterSec.endIndex && afterSec[digitEnd].value == 0x20 else { return false }
        let contentStart = afterSec.index(after: digitEnd)
        let newCore = String(afterSec[contentStart...]).trimmingCharacters(in: .whitespaces)
        // Reject empty replacement (would delete a sentence) or stray § inside content.
        guard !newCore.isEmpty && !newCore.unicodeScalars.contains(where: { $0.value == 0x00A7 }) else { return false }

        lastCommittedK = k
        // Drop no-op lines (or accidental standalone ✓ inside a chunk slot) safely;
        // reject mixed text containing a leaked ✓ (e.g. "Fixed sentence ✓").
        if newCore == "✓" || newCore == chunks[k - 1].core {
            return true
        }
        if newCore.unicodeScalars.contains(where: { $0.value == 0x2713 }) {
            return false
        }
        // Another part's text would write over this one, and stand there twice. It goes to its own
        // part, unless that one has its fix already; what the writer typed here stays.
        guard let (part, text) = FixPartMatch.home(of: newCore, writtenFor: k, in: chunks),
              part == k || !editedIndices.contains(part), text != chunks[part - 1].core
        else { return true }
        let orig = chunks[part - 1]
        updatedChunks[part - 1] = FixChunk(lead: orig.lead, core: text, trail: orig.trail)
        editedIndices.insert(part)
        return true
    }

    private func hasUnsafeBoundaryShift() -> Bool {
        func endsSentence(_ s: String) -> Bool {
            var scalars = Array(s.unicodeScalars)
            while let last = scalars.last, FixChunker.isCloser(last) {
                scalars.removeLast()
            }
            guard let last = scalars.last else { return false }
            return FixChunker.isTerminator(last)
        }
        for k in editedIndices where k < chunks.count {
            let origChunk = chunks[k - 1]
            if origChunk.trail.unicodeScalars.contains(where: { $0.value == 0x0A || $0.value == 0x0D }) {
                continue
            }
            if editedIndices.contains(k + 1) { continue }
            let wasEnd = endsSentence(origChunk.core)
            let isEnd = endsSentence(updatedChunks[k - 1].core)
            if wasEnd != isEnd {
                // Only flag if next untouched chunk starts with a letter whose case could break.
                if let nextFirst = chunks[k].core.first, nextFirst.isLetter {
                    return true
                }
            }
        }
        return false
    }

    private static func stripUnmarkedPrefix(_ s: String, chunkCount: Int) -> String {
        let trimmed = trimLeadingWS(s)
        if trimmed.hasPrefix("§0 ") { return String(trimmed.dropFirst(3)) }
        if chunkCount == 1 && trimmed.hasPrefix("§1 ") { return String(trimmed.dropFirst(3)) }
        return String(trimmed)
    }

    private static func stripSectionZeroPrefix(_ s: String) -> String {
        let trimmed = trimLeadingWS(s)
        let scalars = trimmed.unicodeScalars
        let it = scalars.startIndex
        guard it < scalars.endIndex, scalars[it].value == 0x00A7 else { return String(trimmed) }
        let idx0 = scalars.index(after: it)
        guard idx0 < scalars.endIndex, scalars[idx0].value == 0x0030 else { return String(trimmed) }
        let idx2 = scalars.index(after: idx0)
        guard idx2 < scalars.endIndex else { return String(trimmed) }
        let v = scalars[idx2].value
        if v == 0x20 || v == 0x0A {
            return String(scalars[scalars.index(after: idx2)...])
        }
        if v == 0x0D {
            let afterCR = scalars.index(after: idx2)
            if afterCR < scalars.endIndex && scalars[afterCR].value == 0x0A {
                return String(scalars[scalars.index(after: afterCR)...])
            }
            return String(scalars[afterCR...])
        }
        return String(trimmed)
    }
}
