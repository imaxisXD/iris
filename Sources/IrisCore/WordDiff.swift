import Foundation

/// Word-level diff between the user's text and the model's text, used to show
/// exactly what changed and to judge whether a "fix" turned into a rewrite.
public enum WordDiff {
    public enum Segment: Equatable, Sendable {
        case same(String)
        case removed(String)
        case added(String)
    }

    private static let maxDPTableCells = 4_000_000
    /// Bounded edit-distance cap for Myers O(ND) fallback when a long draft exceeds the DP cell cap.
    private static let maxMyersEditDistance = 256

    private static let tokenRegex = try! NSRegularExpression(
        pattern: "\\s+|[\\p{L}\\p{M}\\p{N}_]+(?:['’][\\p{L}\\p{M}\\p{N}_]+)*|" + Protector.placeholderPattern + "|\\X"
    )

    /// Splits into words (keeping apostrophes: "it's", "don’t"), whitespace runs,
    /// and single punctuation marks, so "its" -> "it's" is one word change.
    public static func tokenize(_ text: String) -> [String] {
        let ns = text as NSString
        return tokenRegex.matches(in: text, range: NSRange(location: 0, length: ns.length))
            .map { ns.substring(with: $0.range) }
    }

    public static func diff(_ old: String, _ new: String) -> [Segment] {
        if old == new {
            return old.isEmpty ? [] : [.same(old)]
        }

        // Fast token-boundary-safe pre-trim before ICU regex tokenization so long documents with
        // local edits (e.g. Hybrid Edit-only Fix changing 1–2 sentences) never tokenize unchanged prose.
        let (preOld, sufOld, preNew, sufNew) = commonTokenSafeBounds(old, new)
        let unchangedPrefix = preOld > old.startIndex ? String(old[..<preOld]) : ""
        let unchangedSuffix = sufOld < old.endIndex ? String(old[sufOld...]) : ""
        let a = preOld < sufOld ? tokenize(String(old[preOld..<sufOld])) : []
        let b = preNew < sufNew ? tokenize(String(new[preNew..<sufNew])) : []

        // Strip common prefix and suffix before running DP so minor edits on long drafts
        // avoid allocating and scanning an O(N*M) table over unchanged text.
        var prefixLen = 0
        let minLen = min(a.count, b.count)
        while prefixLen < minLen && a[prefixLen] == b[prefixLen] {
            prefixLen += 1
        }
        var suffixLen = 0
        while suffixLen < (minLen - prefixLen)
            && a[a.count - 1 - suffixLen] == b[b.count - 1 - suffixLen]
        {
            suffixLen += 1
        }

        let aMidCount = a.count - prefixLen - suffixLen
        let bMidCount = b.count - prefixLen - suffixLen
        var raw: [Segment] = []
        raw.reserveCapacity(a.count + b.count + 2)

        if !unchangedPrefix.isEmpty {
            raw.append(.same(unchangedPrefix))
        }
        for k in 0 ..< prefixLen {
            raw.append(.same(a[k]))
        }

        if aMidCount == 0 {
            for k in prefixLen ..< (prefixLen + bMidCount) {
                raw.append(.added(b[k]))
            }
        } else if bMidCount == 0 {
            for k in prefixLen ..< (prefixLen + aMidCount) {
                raw.append(.removed(a[k]))
            }
        } else {
            // Intern changed middle tokens to Int32 IDs so every inner-loop comparison is a
            // 1-cycle integer compare instead of Swift canonical Unicode String equality.
            var vocab: [String: Int32] = [:]
            vocab.reserveCapacity(aMidCount + bMidCount)
            var isWhitespaceID: [Bool] = []
            isWhitespaceID.reserveCapacity(aMidCount + bMidCount)
            var aIds = [Int32]()
            aIds.reserveCapacity(aMidCount)
            var bIds = [Int32]()
            bIds.reserveCapacity(bMidCount)

            @inline(__always)
            func intern(_ tok: String) -> Int32 {
                if let existing = vocab[tok] { return existing }
                let id = Int32(isWhitespaceID.count)
                vocab[tok] = id
                isWhitespaceID.append(tok.utf8.allSatisfy { $0 == 0x20 || $0 == 0x09 || $0 == 0x0A || $0 == 0x0D })
                return id
            }

            let aMid = Array(a[prefixLen ..< (prefixLen + aMidCount)])
            let bMid = Array(b[prefixLen ..< (prefixLen + bMidCount)])
            for tok in aMid { aIds.append(intern(tok)) }
            for tok in bMid { bIds.append(intern(tok)) }

            diffParagraphsOrAnchored(
                a: aMid, aIds: aIds,
                b: bMid, bIds: bIds,
                vocabCount: isWhitespaceID.count,
                isWhitespaceID: isWhitespaceID,
                into: &raw
            )
        }

        for k in (a.count - suffixLen) ..< a.count {
            raw.append(.same(a[k]))
        }
        if !unchangedSuffix.isEmpty {
            raw.append(.same(unchangedSuffix))
        }

        return merge(absorbingSpaces(raw))
    }

    /// Finds common prefix and suffix boundaries guaranteed to fall cleanly between `tokenRegex`
    /// tokens in both strings (specifically between an ASCII space/tab/LF whitespace run and a
    /// non-whitespace printable ASCII byte, so `\s+`, words, placeholders, CRLF, and combining
    /// marks are never split across the boundary).
    private static func commonTokenSafeBounds(
        _ old: String, _ new: String
    ) -> (preOld: String.Index, sufOld: String.Index, preNew: String.Index, sufNew: String.Index) {
        let u1 = old.utf8
        let u2 = new.utf8
        @inline(__always)
        func isASCIIWS(_ b: UInt8) -> Bool { b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D }
        @inline(__always)
        func isSafeNonWSASCII(_ b: UInt8) -> Bool { b >= 0x21 && b <= 0x7E }

        var i1 = u1.startIndex
        var i2 = u2.startIndex
        var safePre1 = i1
        var safePre2 = i2
        var prevWasWS = false
        while i1 < u1.endIndex && i2 < u2.endIndex {
            let b1 = u1[i1]
            let b2 = u2[i2]
            if prevWasWS && isSafeNonWSASCII(b1) && isSafeNonWSASCII(b2) {
                safePre1 = i1
                safePre2 = i2
            }
            if b1 != b2 { break }
            prevWasWS = isASCIIWS(b1)
            i1 = u1.index(after: i1)
            i2 = u2.index(after: i2)
        }
        if prevWasWS {
            let ok1 = i1 == u1.endIndex || isSafeNonWSASCII(u1[i1])
            let ok2 = i2 == u2.endIndex || isSafeNonWSASCII(u2[i2])
            if ok1 && ok2 {
                safePre1 = i1
                safePre2 = i2
            }
        }

        var e1 = u1.endIndex
        var e2 = u2.endIndex
        var safeSuf1 = e1
        var safeSuf2 = e2
        while e1 > safePre1 && e2 > safePre2 {
            let p1 = u1.index(before: e1)
            let p2 = u2.index(before: e2)
            let b1 = u1[p1]
            let b2 = u2[p2]
            if b1 != b2 { break }
            if b1 == 0x20 || b1 == 0x09 || b1 == 0x0A {
                if p1 > safePre1 && p2 > safePre2 {
                    let before1 = u1[u1.index(before: p1)]
                    let before2 = u2[u2.index(before: p2)]
                    if isSafeNonWSASCII(before1) && isSafeNonWSASCII(before2) {
                        safeSuf1 = p1
                        safeSuf2 = p2
                    }
                } else if p1 == safePre1 && p2 == safePre2 {
                    safeSuf1 = p1
                    safeSuf2 = p2
                }
            }
            e1 = p1
            e2 = p2
        }
        return (safePre1, safeSuf1, safePre2, safeSuf2)
    }

    /// A lone unchanged space between two changes reads better as part of the change:
    /// "~its look~ it looks" instead of "~its~ it ~look~ looks".
    private static func absorbingSpaces(_ segments: [Segment]) -> [Segment] {
        var out: [Segment] = []
        for (index, segment) in segments.enumerated() {
            if case .same(let s) = segment, s.allSatisfy(\.isWhitespace),
                index > 0, index < segments.count - 1,
                isChange(segments[index - 1]), isChange(segments[index + 1])
            {
                out.append(.removed(s))
                out.append(.added(s))
            } else {
                out.append(segment)
            }
        }
        // Group removals before additions within each run of changes.
        var grouped: [Segment] = []
        var removed: [Segment] = []
        var added: [Segment] = []
        func flush() {
            grouped += removed + added
            removed.removeAll(); added.removeAll()
        }
        for segment in out {
            switch segment {
            case .removed: removed.append(segment)
            case .added: added.append(segment)
            case .same: flush(); grouped.append(segment)
            }
        }
        flush()
        return grouped
    }

    private static func merge(_ segments: [Segment]) -> [Segment] {
        var out: [Segment] = []
        for segment in segments {
            switch (out.last, segment) {
            case (.same(let x)?, .same(let y)): out[out.count - 1] = .same(x + y)
            case (.removed(let x)?, .removed(let y)): out[out.count - 1] = .removed(x + y)
            case (.added(let x)?, .added(let y)): out[out.count - 1] = .added(x + y)
            default: out.append(segment)
            }
        }
        return out
    }

    private static func hasParagraphBreakToken(_ s: String) -> Bool {
        var breaks = 0
        let bytes = Array(s.utf8)
        var i = 0
        while i < bytes.count {
            if bytes[i] == 0x0D {
                breaks += 1
                if i + 1 < bytes.count && bytes[i + 1] == 0x0A { i += 2 } else { i += 1 }
            } else if bytes[i] == 0x0A {
                breaks += 1
                i += 1
            } else {
                return false
            }
            if breaks >= 2 { return true }
        }
        return false
    }

    private struct ParaSpan {
        let body: Range<Int>
        let sep: Int?  // index of `\n\n` whitespace token immediately after `body`, if any
        let hash: UInt64
    }

    private static func splitParagraphSpans(tokens: [String], ids: [Int32]) -> [ParaSpan] {
        var spans: [ParaSpan] = []
        var start = 0
        var h: UInt64 = 0xcbf2_9ce4_8422_2325
        for i in 0 ..< tokens.count {
            if hasParagraphBreakToken(tokens[i]) {
                spans.append(ParaSpan(body: start..<i, sep: i, hash: h))
                start = i + 1
                h = 0xcbf2_9ce4_8422_2325
            } else {
                h = (h ^ UInt64(bitPattern: Int64(ids[i]))) &* 0x100_0000_01b3
            }
        }
        spans.append(ParaSpan(body: start..<tokens.count, sep: nil, hash: h))
        return spans
    }

    /// Splits large multi-paragraph diffs on identical `\n\n` paragraph anchors (or 1:1 paragraphs
    /// when counts match), then uses Patience unique-word anchoring before running Int32 LCS/Myers.
    private static func diffParagraphsOrAnchored(
        a: [String], aIds: [Int32],
        b: [String], bIds: [Int32],
        vocabCount: Int,
        isWhitespaceID: [Bool],
        into raw: inout [Segment]
    ) {
        let n = a.count, m = b.count
        // Small/medium diffs go straight to Int32 LCS without paragraph/anchor overhead.
        if (n + 1) <= 65_536 / (m + 1) {
            diffCoreInt32(
                a: a, aIds: aIds, aRange: 0..<n,
                b: b, bIds: bIds, bRange: 0..<m,
                into: &raw
            )
            return
        }

        let parasA = splitParagraphSpans(tokens: a, ids: aIds)
        let parasB = splitParagraphSpans(tokens: b, ids: bIds)

        if parasA.count >= 2 && parasB.count >= 2 {
            // Anchor strictly on verified identical paragraphs via tiny paragraph-level LCS.
            // Never assume equal paragraph counts mean 1:1 alignment (a tone can drop a Subject
            // line and add a sign-off, shifting every intermediate paragraph by one).
            let paCount = parasA.count, pbCount = parasB.count
            if (paCount + 1) * (pbCount + 1) <= 4096 {
                let strideP = pbCount + 1
                var pLcs = [Int32](repeating: 0, count: (paCount + 1) * strideP)
                for i in stride(from: paCount - 1, through: 0, by: -1) {
                    let row = i * strideP, next = row + strideP
                    let pa = parasA[i]
                    for j in stride(from: pbCount - 1, through: 0, by: -1) {
                        let pb = parasB[j]
                        if pa.hash == pb.hash && aIds[pa.body].elementsEqual(bIds[pb.body]) {
                            pLcs[row + j] = pLcs[next + j + 1] + 1
                        } else {
                            let down = pLcs[next + j], right = pLcs[row + j + 1]
                            pLcs[row + j] = down >= right ? down : right
                        }
                    }
                }
                var anchors: [(Int, Int)] = []
                var pi = 0, pj = 0
                while pi < paCount && pj < pbCount {
                    let pa = parasA[pi], pb = parasB[pj]
                    if pa.hash == pb.hash && aIds[pa.body].elementsEqual(bIds[pb.body]) {
                        anchors.append((pi, pj))
                        pi += 1; pj += 1
                    } else if pLcs[(pi + 1) * strideP + pj] >= pLcs[pi * strideP + pj + 1] {
                        pi += 1
                    } else {
                        pj += 1
                    }
                }
                if !anchors.isEmpty {
                    var aCur = 0, bCur = 0
                    for (ai, bi) in anchors {
                        let pa = parasA[ai], pb = parasB[bi]
                        if aCur < pa.body.lowerBound || bCur < pb.body.lowerBound {
                            diffAnchoredInt32(
                                a: a, aIds: aIds, aRange: aCur..<pa.body.lowerBound,
                                b: b, bIds: bIds, bRange: bCur..<pb.body.lowerBound,
                                vocabCount: vocabCount, isWhitespaceID: isWhitespaceID,
                                into: &raw
                            )
                        }
                        for idx in pa.body { raw.append(.same(a[idx])) }
                        aCur = pa.body.upperBound
                        bCur = pb.body.upperBound
                    }
                    if aCur < n || bCur < m {
                        diffAnchoredInt32(
                            a: a, aIds: aIds, aRange: aCur..<n,
                            b: b, bIds: bIds, bRange: bCur..<m,
                            vocabCount: vocabCount, isWhitespaceID: isWhitespaceID,
                            into: &raw
                        )
                    }
                    return
                }
            }
        }

        diffAnchoredInt32(
            a: a, aIds: aIds, aRange: 0..<n,
            b: b, bIds: bIds, bRange: 0..<m,
            vocabCount: vocabCount, isWhitespaceID: isWhitespaceID,
            into: &raw
        )
    }

    /// Splits a large token range using Patience unique-word LIS anchors before Int32 LCS/Myers so
    /// even a single giant 6,000-char paragraph with zero `\n\n` breaks stays fast and never
    /// overflows `maxDPTableCells`.
    private static func diffAnchoredInt32(
        a: [String], aIds: [Int32], aRange: Range<Int>,
        b: [String], bIds: [Int32], bRange: Range<Int>,
        vocabCount: Int,
        isWhitespaceID: [Bool],
        into raw: inout [Segment]
    ) {
        var aLo = aRange.lowerBound, aHi = aRange.upperBound
        var bLo = bRange.lowerBound, bHi = bRange.upperBound
        while aLo < aHi && bLo < bHi && aIds[aLo] == bIds[bLo] {
            raw.append(.same(a[aLo]))
            aLo += 1; bLo += 1
        }
        var suffixCount = 0
        while (aHi - suffixCount) > aLo && (bHi - suffixCount) > bLo
            && aIds[aHi - 1 - suffixCount] == bIds[bHi - 1 - suffixCount]
        {
            suffixCount += 1
        }
        let aMidHi = aHi - suffixCount
        let bMidHi = bHi - suffixCount
        let n = aMidHi - aLo
        let m = bMidHi - bLo

        if n == 0 {
            for k in bLo..<bMidHi { raw.append(.added(b[k])) }
        } else if m == 0 {
            for k in aLo..<aMidHi { raw.append(.removed(a[k])) }
        } else if (n + 1) <= 250_000 / (m + 1) {
            diffCoreInt32(
                a: a, aIds: aIds, aRange: aLo..<aMidHi,
                b: b, bIds: bIds, bRange: bLo..<bMidHi,
                into: &raw
            )
        } else {
            // Find unique non-whitespace tokens present once in aLo..<aMidHi and once in bLo..<bMidHi.
            var aCount = [Int32](repeating: 0, count: vocabCount)
            var aPos = [Int](repeating: 0, count: vocabCount)
            var bCount = [Int32](repeating: 0, count: vocabCount)
            var bPos = [Int](repeating: 0, count: vocabCount)
            for idx in aLo..<aMidHi {
                let id = Int(aIds[idx])
                if !isWhitespaceID[id] {
                    aCount[id] += 1
                    aPos[id] = idx
                }
            }
            for idx in bLo..<bMidHi {
                let id = Int(bIds[idx])
                if !isWhitespaceID[id] {
                    bCount[id] += 1
                    bPos[id] = idx
                }
            }
            var pairs: [(a: Int, b: Int)] = []
            for idx in aLo..<aMidHi {
                let id = Int(aIds[idx])
                if aCount[id] == 1 && bCount[id] == 1 {
                    pairs.append((idx, bPos[id]))
                }
            }
            let anchors = patienceLIS(pairs)
            if anchors.isEmpty {
                diffCoreInt32(
                    a: a, aIds: aIds, aRange: aLo..<aMidHi,
                    b: b, bIds: bIds, bRange: bLo..<bMidHi,
                    into: &raw
                )
            } else {
                var ca = aLo, cb = bLo
                for anchor in anchors {
                    if ca < anchor.a || cb < anchor.b {
                        diffCoreInt32(
                            a: a, aIds: aIds, aRange: ca..<anchor.a,
                            b: b, bIds: bIds, bRange: cb..<anchor.b,
                            into: &raw
                        )
                    }
                    raw.append(.same(a[anchor.a]))
                    ca = anchor.a + 1
                    cb = anchor.b + 1
                }
                if ca < aMidHi || cb < bMidHi {
                    diffCoreInt32(
                        a: a, aIds: aIds, aRange: ca..<aMidHi,
                        b: b, bIds: bIds, bRange: cb..<bMidHi,
                        into: &raw
                    )
                }
            }
        }

        for k in aMidHi..<aHi { raw.append(.same(a[k])) }
    }

    /// O(K log K) Longest Increasing Subsequence over `b` indices of unique-token anchor pairs.
    private static func patienceLIS(_ pairs: [(a: Int, b: Int)]) -> [(a: Int, b: Int)] {
        guard !pairs.isEmpty else { return [] }
        var tails: [Int] = []  // indices into `pairs`
        var prev = [Int](repeating: -1, count: pairs.count)
        tails.reserveCapacity(pairs.count)
        for i in 0 ..< pairs.count {
            let bVal = pairs[i].b
            var lo = 0, hi = tails.count
            while lo < hi {
                let mid = (lo + hi) >> 1
                if pairs[tails[mid]].b < bVal { lo = mid + 1 } else { hi = mid }
            }
            if lo > 0 { prev[i] = tails[lo - 1] }
            if lo == tails.count {
                tails.append(i)
            } else {
                tails[lo] = i
            }
        }
        var out: [(a: Int, b: Int)] = []
        out.reserveCapacity(tails.count)
        var cur = tails[tails.count - 1]
        while cur >= 0 {
            out.append(pairs[cur])
            cur = prev[cur]
        }
        return out.reversed()
    }

    /// Exact Int32 LCS (with bounded Myers O(ND) fallback when exceeding `maxDPTableCells`).
    private static func diffCoreInt32(
        a: [String], aIds: [Int32], aRange: Range<Int>,
        b: [String], bIds: [Int32], bRange: Range<Int>,
        into raw: inout [Segment]
    ) {
        var aLo = aRange.lowerBound, aHi = aRange.upperBound
        var bLo = bRange.lowerBound, bHi = bRange.upperBound
        while aLo < aHi && bLo < bHi && aIds[aLo] == bIds[bLo] {
            raw.append(.same(a[aLo]))
            aLo += 1; bLo += 1
        }
        var suffixCount = 0
        while (aHi - suffixCount) > aLo && (bHi - suffixCount) > bLo
            && aIds[aHi - 1 - suffixCount] == bIds[bHi - 1 - suffixCount]
        {
            suffixCount += 1
        }
        let aMidHi = aHi - suffixCount
        let bMidHi = bHi - suffixCount
        let n = aMidHi - aLo
        let m = bMidHi - bLo

        if n == 0 {
            for k in bLo..<bMidHi { raw.append(.added(b[k])) }
        } else if m == 0 {
            for k in aLo..<aMidHi { raw.append(.removed(a[k])) }
        } else if (n + 1) > Self.maxDPTableCells / (m + 1) {
            if let myers = myersDiffInt32(
                a: a, aIds: aIds, aRange: aLo..<aMidHi,
                b: b, bIds: bIds, bRange: bLo..<bMidHi,
                maxD: Self.maxMyersEditDistance
            ) {
                raw.append(contentsOf: myers)
            } else {
                for k in aLo..<aMidHi { raw.append(.removed(a[k])) }
                for k in bLo..<bMidHi { raw.append(.added(b[k])) }
            }
        } else {
            let strideM = m + 1
            var lcs = [Int32](repeating: 0, count: (n + 1) * strideM)
            for i in stride(from: n - 1, through: 0, by: -1) {
                let rowOff = i * strideM
                let nextRowOff = rowOff + strideM
                let ai = aIds[aLo + i]
                for j in stride(from: m - 1, through: 0, by: -1) {
                    if ai == bIds[bLo + j] {
                        lcs[rowOff + j] = lcs[nextRowOff + j + 1] + 1
                    } else {
                        let down = lcs[nextRowOff + j]
                        let right = lcs[rowOff + j + 1]
                        lcs[rowOff + j] = down >= right ? down : right
                    }
                }
            }

            var i = 0, j = 0
            while i < n && j < m {
                if aIds[aLo + i] == bIds[bLo + j] {
                    raw.append(.same(a[aLo + i])); i += 1; j += 1
                } else if lcs[(i + 1) * strideM + j] >= lcs[i * strideM + j + 1] {
                    raw.append(.removed(a[aLo + i])); i += 1
                } else {
                    raw.append(.added(b[bLo + j])); j += 1
                }
            }
            while i < n { raw.append(.removed(a[aLo + i])); i += 1 }
            while j < m { raw.append(.added(b[bLo + j])); j += 1 }
        }

        for k in aMidHi..<aHi { raw.append(.same(a[k])) }
    }

    /// Bounded Myers O(ND) shortest edit script over Int32 token IDs; returns `nil` if edit distance exceeds `maxD`.
    private static func myersDiffInt32(
        a: [String], aIds: [Int32], aRange: Range<Int>,
        b: [String], bIds: [Int32], bRange: Range<Int>,
        maxD: Int
    ) -> [Segment]? {
        let aBase = aRange.lowerBound, bBase = bRange.lowerBound
        let n = aRange.count, m = bRange.count
        let limit = min(maxD, n + m)
        let offset = limit
        var v = [Int](repeating: 0, count: 2 * limit + 1)
        var trace: [[Int]] = []
        trace.reserveCapacity(min(limit + 1, 64))

        var foundD: Int?
        outer: for d in 0 ... limit {
            trace.append(v)
            for k in stride(from: -d, through: d, by: 2) {
                let ki = k + offset
                var x: Int
                if k == -d || (k != d && v[ki - 1] < v[ki + 1]) {
                    x = v[ki + 1]
                } else {
                    x = v[ki - 1] + 1
                }
                var y = x - k
                while x < n && y < m && aIds[aBase + x] == bIds[bBase + y] {
                    x += 1
                    y += 1
                }
                v[ki] = x
                if x == n && y == m {
                    foundD = d
                    break outer
                }
            }
        }
        guard let dFinal = foundD else { return nil }

        var reversed: [Segment] = []
        var x = n, y = m
        for d in stride(from: dFinal, through: 1, by: -1) {
            let prevV = trace[d]
            let k = x - y
            let prevK: Int
            if k == -d || (k != d && prevV[k - 1 + offset] < prevV[k + 1 + offset]) {
                prevK = k + 1
            } else {
                prevK = k - 1
            }
            let prevX = prevV[prevK + offset]
            let prevY = prevX - prevK
            while x > prevX && y > prevY {
                x -= 1; y -= 1
                reversed.append(.same(a[aBase + x]))
            }
            if x == prevX {
                y -= 1
                reversed.append(.added(b[bBase + y]))
            } else {
                x -= 1
                reversed.append(.removed(a[aBase + x]))
            }
        }
        while x > 0 && y > 0 {
            x -= 1; y -= 1
            reversed.append(.same(a[aBase + x]))
        }
        return reversed.reversed()
    }

    private static func isChange(_ s: Segment) -> Bool {
        if case .same = s { return false }
        return true
    }
}
