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
/// It goes by the words. A text that has every word of its part, spelled better, is that part's, even
/// when another line reads just like it ("Bred" and "Bread"). One that has a word of its own instead
/// ("blue" for "red") isn't, when it's another line's text. As close to its own as to another ("run" and
/// "rang", put right as "ran") it stays its own. And when it isn't plain whose it is, what the writer
/// typed stays.
enum FixPartMatch {
    /// How much of the text another part has to have...
    static let closeEnough = 0.75
    /// ...and by how much it has to beat the part the text was written for, to have it reworded.
    static let clearlyCloser = 0.4
    /// Below this two lines have nothing to do with each other: not worth a closer look.
    static let related = 0.3
    /// The start of a line is enough to say how like another it is, and quick to compare. Whether a word is gone
    /// from it (`Changes`) goes by all of it.
    static let read = 300

    /// The part `text`, written for part `k`, belongs to (both from 1), and how it reads there: under
    /// the writer's own number. Nil when it isn't part `k`'s and nothing says whose it is.
    static func home(of text: String, writtenFor k: Int, in lines: [Line]) -> (part: Int, text: String)? {
        let new = Line(text), own = lines[k - 1]
        let changes = Changes(from: own, to: new)
        // Its own words, spelled better, are its own unless the number says otherwise. Most fixes end here.
        let isOwn = changes.count == 0 && (new.number == nil || new.number == own.number)
        let kept = likeness(new.letters, own.letters)
        if !isOwn, !new.letters.isEmpty {
            /// How many letters it takes to get to the text from a line that's this much like it.
            func letters(from line: Line, _ like: Double) -> Int {
                Int(((1 - like) * Double(max(line.letters.count, new.letters.count))).rounded())
            }
            // Its own number is gone from it: a line that has the new one is as good as named.
            let digits = figures(new.letters), isOtherNumber = !digits.isEmpty && digits != figures(own.letters)
            // The parts it could be. Its neighbours below first: that's where a slip in the counting lands.
            var others: [(part: Int, line: Line, likeness: Double, named: Bool)] = []
            let least = max(related, min(kept, closeEnough))
            for j in Array(k..<lines.count) + Array(0..<(k - 1)) {
                let line = lines[j], like = likeness(new.letters, line.letters, atLeast: least)
                guard like >= least else { continue }
                let named = (new.number != nil && line.number == new.number && own.number != new.number)
                    || (isOtherNumber && digits == figures(line.letters))
                others.append((j + 1, line, like, named))
            }
            // The closest first, and of two alike the one whose number it has. The sort keeps their order.
            others = others.enumerated().sorted {
                ($1.element.likeness, $1.element.named ? 1 : 0, $0.offset) < ($0.element.likeness, $0.element.named ? 1 : 0, $1.offset)
            }.map(\.element)
            // The same words, spelled better: it can be that line.
            for other in others where changes.count > 0 || (other.named && other.likeness >= kept) {
                let its = Changes(from: other.line, to: new)
                guard its.count == 0 else { continue }
                let there = (other.part, new.under(other.line.mark))
                if changes.count == 0 { return there }
                let isCopy = other.line.words == new.words
                if changes.areGrammar {
                    // "run" that became "ran" is this line's own fix, however much the next line's "rang" looks like
                    // it. With "ran" in the next line, or "blak" there for the "black" that "blue" became, or with that
                    // line's number, it could be either's: both stay as typed.
                    let isNearer = letters(from: other.line, other.likeness) < letters(from: own, kept)
                    let isEithers = isCopy || (its.areTypos && (isNearer || changes.added.allSatisfy(other.line.words.contains)))
                    return isEithers || (new.number != nil && new.number != own.number) ? nil : (k, text)
                }
                // "was" for "am" is its own fix too. With one word of it changed, or half its letters there still, the
                // text doesn't go to a line it would only take a sign from ("ready?"), or one with "court" for the
                // "courthouse" that stands here. It stays when it's far nearer to its own, and else both are as typed.
                if changes.count < new.words.count, changes.count == 1 || kept >= 0.5 {
                    if isCopy, changes.count == 1 || other.line.rest.lowercased() != new.rest.lowercased() { return nil }
                    if !other.named {
                        if letters(from: own, kept) + 1 < letters(from: other.line, other.likeness) { return (k, text) }
                        if its.respelled.contains(where: own.words.contains) { return nil }
                    }
                }
                // Another word than its own. Not when it would take a letter or an ending from a line that may be
                // right as it is, unless nothing else in it is like its own.
                return isCopy || its.areTypos || (kept < related && new.words.count > 1) ? there : nil
            }
            for other in others where changes.count > 0 && (other.likeness > kept || other.named) {
                let isClose = other.likeness >= closeEnough
                guard isClose || kept < related else { continue }
                let its = Changes(from: other.line, to: new)
                // A piece of the other line, which may end in the middle of a word, and nothing of its own.
                if its.lost > 0, its.added.count <= 1, kept < related { return nil }
                guard isClose else { continue }
                let isFar = other.likeness - kept >= clearlyCloser
                if its.count >= changes.count, !other.named {
                    // As much of a change there as here: "took" is "take" put right, however near "tool" is.
                    if changes.areGrammar || !isFar { continue }
                    return nil
                }
                // Reworded, and far from its own. Never when that would take a word from the other line, or
                // change a figure in it.
                let isWhole = its.lost == 0 && figures(other.line.letters) == figures(new.letters)
                return isFar && isWhole ? (other.part, new.under(other.line.mark)) : nil
            }
        }
        // "7." that became the "8." of another line. A list the writer misnumbered may be put right.
        if let was = own.number, let now = new.number, was != now {
            let numbers = lines.map(\.number)
            if numbers.contains(now), numbers.filter({ $0 == was }).count == 1 {
                return kept > 1 - clearlyCloser ? (k, new.under(own.mark)) : nil
            }
        }
        return (k, text)
    }

    /// A word without case and marks.
    struct Word: Equatable, Sendable {
        let letters: [Unicode.Scalar]
        /// It has a digit, a sign or a picture in it.
        let hasFigures: Bool
        /// It's of a script that puts no spaces between words, so it can be a whole line.
        let isUnspaced: Bool
        /// It has a capital, and isn't the first of its line.
        let isName: Bool

        init(_ letters: [Unicode.Scalar], isName: Bool = false) {
            self.letters = letters
            self.isName = isName
            hasFigures = letters.contains(where: FixPartMatch.isFigure)
            isUnspaced = letters.contains(where: FixPartMatch.isUnspaced)
        }

        static func == (a: Word, b: Word) -> Bool { a.letters == b.letters }
    }

    struct Line: Sendable {
        /// What stands in front, as the writer typed it: "7. ", "(b) ", "- [x] ", or nothing.
        let mark: String
        /// The writer's own number in it, or letter: "7", "b", "iv".
        let number: String?
        /// The text after it.
        let rest: String
        /// The words of that text, without case and marks.
        let words: [Word]
        /// The same without the spaces, as far as it's read.
        let letters: [Unicode.Scalar]

        init(_ text: String) {
            let all = Substring(text).unicodeScalars
            var after = all
            number = Self.takeNumber(from: &after)
            if number == nil { Self.takeBullet(from: &after) }
            if after.startIndex > all.startIndex {
                after = after.drop { $0.properties.isWhitespace }
            }
            if number == nil, after.startIndex > all.startIndex { Self.takeBox(from: &after) }
            mark = String(all[..<after.startIndex])
            rest = String(after)
            var words: [Word] = []
            for word in after.split(whereSeparator: \.properties.isWhitespace) {
                let plain = Self.plain(String(word).lowercased().unicodeScalars[...])
                guard !plain.isEmpty else { continue }
                let first = word.first { $0.properties.isAlphabetic }
                words.append(Word(plain, isName: !words.isEmpty && first?.properties.isUppercase == true))
            }
            self.words = words
            letters = Array(words.lazy.flatMap(\.letters).prefix(FixPartMatch.read))
        }

        /// This text behind another line's mark, which it may have already.
        func under(_ mark: String) -> String { rest.hasPrefix(mark) ? rest : mark + rest }

        /// "7." and "7)", not "7.5", "7:30" or "7 eggs"; "b)", "b. " and "iv) "; and the ones of a Japanese list.
        private static func takeNumber(from text: inout Substring.UnicodeScalarView) -> String? {
            var after = text
            if let first = after.first, (0x2460...0x2473).contains(first.value) {
                text.removeFirst()
                return String(first.value - 0x245F)
            }
            let opened = after.first == "(" || after.first == "（"
            if opened { after.removeFirst() }
            var value = 0, digits = 0
            while digits < 4, let digit = after.first.flatMap(FixPartMatch.digit) {
                value = value * 10 + digit
                digits += 1
                after.removeFirst()
            }
            if digits > 0 {
                guard let end = after.popFirst(), ".)．）、".unicodeScalars.contains(end),
                    after.first.flatMap(FixPartMatch.digit) == nil else { return nil }
                text = after
                return String(value)
            }
            let letters = after.prefix { $0.properties.isAlphabetic && !$0.properties.isIdeographic }
            guard letters.count == 1 || ((2...5).contains(letters.count)
                && (letters.allSatisfy("ivx".unicodeScalars.contains) || letters.allSatisfy("IVX".unicodeScalars.contains)))
            else { return nil }
            after = after[letters.endIndex...]
            guard let end = after.popFirst(), ".)．）".unicodeScalars.contains(end),
                // "a)milk", but "e.g." and "(s)he" are words.
                after.first.map({ $0.properties.isWhitespace || (end == ")" && !opened) }) ?? true else { return nil }
            text = after
            return String(letters).lowercased()
        }

        /// "- ", "* ", "•" and the like. The minus of "-5 degrees" and the stars of "*important*" are text.
        private static func takeBullet(from text: inout Substring.UnicodeScalarView) {
            let round = text.drop { "•·・●○▪◦‣■□".unicodeScalars.contains($0) }
            if round.startIndex > text.startIndex { text = round; return }
            let after = text.drop { "-*–".unicodeScalars.contains($0) }
            guard after.startIndex > text.startIndex, let next = after.first else { return }
            // "-milk" is one too.
            guard next.properties.isWhitespace || (text.index(after: text.startIndex) == after.startIndex
                && next.properties.isAlphabetic && !after.contains("*")) else { return }
            text = after
        }

        /// The box of a to-do, ticked or not.
        private static func takeBox(from text: inout Substring.UnicodeScalarView) {
            let box = Array(text.prefix(4))
            guard box.count == 4, box[0] == "[", " xX".unicodeScalars.contains(box[1]), box[2] == "]", box[3] == " " else { return }
            text = text.dropFirst(4)
        }

        /// A word's letters and figures. A point and a minus only count in a number: "1.5" isn't "15".
        private static func plain(_ word: Substring.UnicodeScalarView) -> [Unicode.Scalar] {
            let all = Array(word)
            return all.indices.compactMap { i in
                let c = all[i]
                if (0x61...0x7A).contains(c.value) || (0x30...0x39).contains(c.value) { return c }
                let isBeforeDigit = i + 1 < all.count && FixPartMatch.digit(all[i + 1]) != nil
                let isAfterDigit = i > 0 && FixPartMatch.digit(all[i - 1]) != nil
                if c == "." { return isAfterDigit && isBeforeDigit ? c : nil }
                if c == "-" || c == "−" { return isBeforeDigit && i == 0 ? "-" : nil }
                if let digit = FixPartMatch.digit(c) { return Unicode.Scalar(UInt8(48 + digit)) }
                if c == "\u{FE0E}" || c == "\u{FE0F}" { return nil }
                return CharacterSet.alphanumerics.contains(c) || FixPartMatch.isFigure(c) ? c : nil
            }
        }
    }

    /// A digit of any script's own numbers, but not 五, which is a word too.
    private static func digit(_ c: Unicode.Scalar) -> Int? {
        if c.isASCII { return (0x30...0x39).contains(c.value) ? Int(c.value) - 0x30 : nil }
        return c.properties.numericType == .decimal ? c.properties.numericValue.map { Int($0) } : nil
    }

    private static func isFigure(_ c: Unicode.Scalar) -> Bool {
        if c.isASCII {
            switch c {
            case "0"..."9", ".", "-", "+", "=", "<", ">", "$", "#", "%", "&", "@": return true
            default: return false
            }
        }
        switch c.properties.generalCategory {
        case .mathSymbol, .currencySymbol, .otherSymbol: return true
        default: return false
        }
    }

    /// What it takes to get from a line to a corrected text, beyond spelling: words that are gone, new, or
    /// another word than before.
    struct Changes {
        let count: Int
        /// The ones that are gone with nothing in their place.
        let lost: Int
        /// The words the line hadn't, not even misspelled.
        private(set) var added: [Word] = []
        /// The words that were short and nearly the same, which can be another word ("car" for "cart").
        private(set) var respelled: [Word] = []
        /// Whether they can all be grammar: a small word more or less, or another form of a word ("ran" for "run").
        private(set) var areGrammar = true
        /// Whether every word spelled better was plainly misspelled: not "rang" for "ran", or "shops" for "shop".
        private(set) var areTypos = true

        init(from line: Line, to text: Line) {
            var a = line.words[...], b = text.words[...]
            while let x = a.first, x == b.first { a.removeFirst(); b.removeFirst() }
            while let x = a.last, x == b.last { a.removeLast(); b.removeLast() }
            let old = Array(a), new = Array(b)
            // The cheapest way from each place on: every change is 1000, and one that loses a word 1 more.
            var cost = [[Int]](repeating: [Int](repeating: 0, count: new.count + 1), count: old.count + 1)
            for i in stride(from: old.count, through: 0, by: -1) {
                for j in stride(from: new.count, through: 0, by: -1) {
                    if i == old.count || j == new.count {
                        cost[i][j] = (old.count - i) * 1001 + (new.count - j) * 1000
                        continue
                    }
                    let x = old[i], y = new[j]
                    if FixPartMatch.isSpelling(y, of: x) { cost[i][j] = cost[i + 1][j + 1]; continue }
                    // "the the" may lose one.
                    let isTwice = i > 0 && x == old[i - 1] && !x.hasFigures
                    var best = min(cost[i + 1][j] + (isTwice ? 0 : 1001), cost[i][j + 1] + 1000,
                                   cost[i + 1][j + 1] + (FixPartMatch.isShortened(y, from: x) ? 1001 : 1000))
                    // "5:30" for "5 30", "a lot" for "alot", and "as soon as possible" for "asap".
                    if let n = Self.joining(old[i...], into: y) { best = min(best, cost[i + n][j + 1]) }
                    if let n = Self.joining(new[j...], into: x) { best = min(best, cost[i + 1][j + n]) }
                    let initials = x.letters
                    if (2...6).contains(initials.count), j + initials.count <= new.count,
                        initials.indices.allSatisfy({ new[j + $0].letters[0] == initials[$0] }) {
                        best = min(best, cost[i + 1][j + initials.count])
                    }
                    cost[i][j] = best
                }
            }
            count = cost[0][0] / 1000
            lost = cost[0][0] % 1000
            // The same way once more, for what the changes are.
            var i = 0, j = 0
            while i < old.count || j < new.count {
                let x = i < old.count ? old[i] : nil, y = j < new.count ? new[j] : nil
                if let x, let y {
                    if FixPartMatch.isSpelling(y, of: x) {
                        areTypos = areTypos && FixPartMatch.isTypo(x, for: y)
                        if x != y, x.letters.count <= 4 { respelled.append(y) }
                        (i, j) = (i + 1, j + 1)
                        continue
                    }
                    let step = cost[i][j] - cost[i + 1][j + 1]
                    if step == 1000 || step == 1001 {
                        added.append(y)
                        areGrammar = areGrammar && !x.hasFigures && !y.hasFigures && !x.isUnspaced && !y.isUnspaced
                            && !(x.isName && y.isName) && x.letters[0] == y.letters[0]
                        (i, j) = (i + 1, j + 1)
                        continue
                    }
                }
                if let y, cost[i][j] == cost[i][j + 1] + 1000 {
                    added.append(y)
                    areGrammar = areGrammar && !y.hasFigures && !y.isUnspaced && y.letters.count <= 4
                    j += 1
                } else if let x, cost[i][j] == cost[i + 1][j] + 1001 {
                    areGrammar = areGrammar && !x.hasFigures && !x.isUnspaced && x.letters.count <= 3
                    i += 1
                } else if x != nil, let y, let n = Self.joining(old[i...], into: y), cost[i][j] == cost[i + n][j + 1] {
                    (i, j) = (i + n, j + 1)
                } else if let x, y != nil, let n = Self.joining(new[j...], into: x), cost[i][j] == cost[i + 1][j + n] {
                    (i, j) = (i + 1, j + n)
                } else if i < old.count, cost[i][j] == cost[i + 1][j] {
                    i += 1  // the second "the"
                } else {
                    j += old[i].letters.count  // "asap"
                    i += 1
                }
            }
        }

        /// How many of these words, two or three, are `whole` when written as one.
        private static func joining(_ words: ArraySlice<Word>, into whole: Word) -> Int? {
            var rest = whole.letters[...], count = 0
            for word in words.prefix(3) {
                guard rest.starts(with: word.letters) else { return nil }
                rest = rest.dropFirst(word.letters.count)
                count += 1
                if rest.isEmpty { return count > 1 ? count : nil }
            }
            return nil
        }
    }

    /// Whether `word` can be `was` with its spelling put right: "Definitely" for "Definately", "Thanks" for
    /// "thx", "Bread" for "Bred". Not "blue" for "red", "13" for "12", or a name for another ("Anna", "Anne").
    static func isSpelling(_ word: Word, of was: Word) -> Bool {
        let new = word.letters, old = was.letters
        if new == old { return true }
        if word.hasFigures {
            guard was.hasFigures, figures(new) == figures(old) else { return false }
        } else if was.hasFigures {
            // "gr8" and "l8r", but "inv1" isn't "inv".
            guard old.count <= 5, old.filter({ !isFigure($0) }) != new else { return false }
        }
        if was.isUnspaced || word.isUnspaced {
            // In Japanese the small words are hiragana, and what the line is about is the rest.
            func subject(_ letters: [Unicode.Scalar]) -> [Unicode.Scalar] { letters.filter { !(0x3041...0x309F).contains($0.value) } }
            return !old.contains(where: isThaiOrLike) && subject(old) == subject(new) && likeness(old, new, atLeast: 0.8) >= 0.8
        }
        if old.count == 1 { return new.count <= 3 && new.contains(old[0]) }  // "u", "r", "n"
        if old.count > 5 { return likeness(old, new, atLeast: 0.8) >= 0.8 }
        guard new.count > 1, old[0] == new[0] || old[0] == new[1] else { return false }
        let differ = old.count == new.count ? old.indices.filter { old[$0] != new[$0] } : []
        if differ.count == 2, differ[1] == differ[0] + 1, old[differ[0]] == new[differ[1]], old[differ[1]] == new[differ[0]] { return true }
        guard old[0] == new[0], new.count <= 2 * old.count + 1, differ.count != 1 else { return false }
        // All of its letters but one, in order.
        var row = [Int](repeating: 0, count: new.count + 1)
        for x in old {
            var before = 0
            for (j, y) in new.enumerated() {
                let above = row[j + 1]
                row[j + 1] = x == y ? before + 1 : max(above, row[j])
                before = above
            }
        }
        return row[new.count] >= max(2, old.count - 1)
    }

    /// Whether `was`, which `word` puts right, was no word itself as far as one can tell without knowing the
    /// language. A letter less ("rang", "ran") or another ending ("shop", "shops") makes a word of a word.
    private static func isTypo(_ was: Word, for word: Word) -> Bool {
        let old = was.letters, new = word.letters
        if old == new || was.isUnspaced || word.isUnspaced { return true }
        let same = zip(old, new).prefix { $0 == $1 }.count
        let endings = ["", "s", "es", "d", "ed", "ing", "n", "en", "r", "er", "ly"].map { Array($0.unicodeScalars) }
        if same > 1, endings.contains(Array(old[same...])), endings.contains(Array(new[same...])) { return false }
        func single(_ letters: [Unicode.Scalar]) -> [Unicode.Scalar] {
            letters.indices.filter { $0 == 0 || letters[$0] != letters[$0 - 1] }.map { letters[$0] }
        }
        // "Rob" is no "Robert" cut short, and "court" no "courthouse".
        if same == old.count, new.count > old.count + 1 { return false }
        return new.count >= old.count || single(old) == single(new)
    }

    /// What no spelling changes: the digits as they stand, and the signs and pictures in any order ("5$", "$5").
    private static func figures(_ letters: [Unicode.Scalar]) -> [Unicode.Scalar] {
        let all = letters.filter(isFigure)
        func isNumber(_ c: Unicode.Scalar) -> Bool { c == "." || digit(c) != nil }
        return all.filter(isNumber) + all.filter { !isNumber($0) }.sorted()
    }

    /// Whether one long word without spaces came back with a piece missing.
    private static func isShortened(_ new: Word, from old: Word) -> Bool {
        old.isUnspaced && new.letters.count + 2 <= old.letters.count
    }

    /// Scripts that put no spaces between words: Chinese, Japanese, Thai, Lao, Burmese, Khmer.
    private static func isUnspaced(_ c: Unicode.Scalar) -> Bool {
        c.properties.isIdeographic || (0x3041...0x30FF).contains(c.value) || isThaiOrLike(c)
    }

    private static func isThaiOrLike(_ c: Unicode.Scalar) -> Bool {
        (0x0E00...0x0EFF).contains(c.value) || (0x1000...0x109F).contains(c.value) || (0x1780...0x17FF).contains(c.value)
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
        // Past this many differences it can't reach `atLeast` any more.
        let most = Int((Double(longest) * (1 - atLeast)).rounded(.up))
        var before = [Int](repeating: 0, count: m + 1), last = Array(0...m), row = before, least = 0
        for i in 1...n {
            let leastBefore = least
            least = i
            row[0] = i
            for j in 1...m {
                let x = a[from + i - 1], y = b[from + j - 1]
                var best = min(last[j] + 1, row[j - 1] + 1, last[j - 1] + (x == y ? 0 : 1))
                if i > 1, j > 1, x == b[from + j - 2], a[from + i - 2] == y {
                    best = min(best, before[j - 2] + 1)
                }
                row[j] = best
                least = min(least, best)
            }
            if least > most, leastBefore > most { return 0 }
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
    /// The parts as `FixPartMatch` reads them, once there's a fix to place.
    private var lines: [FixPartMatch.Line] = []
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
        if lines.isEmpty { lines = chunks.map { FixPartMatch.Line($0.core) } }
        // Another part's text would write over this one, and stand there twice. It goes to its own
        // part, unless that one has its fix already; what the writer typed here stays.
        guard let (part, text) = FixPartMatch.home(of: newCore, writtenFor: k, in: lines),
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
