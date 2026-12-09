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
        } else if (aMidCount + 1) > Self.maxDPTableCells / (bMidCount + 1) {
            // Very long draft exceeding DP table cap: try bounded Myers O(ND) first so sparse edits
            // (e.g. two typos at opposite ends of a 1,000-word draft) still produce an exact minimal diff.
            if let myers = myersDiff(
                a[prefixLen ..< (prefixLen + aMidCount)],
                b[prefixLen ..< (prefixLen + bMidCount)],
                maxD: Self.maxMyersEditDistance
            ) {
                raw.append(contentsOf: myers)
            } else {
                for k in prefixLen ..< (prefixLen + aMidCount) { raw.append(.removed(a[k])) }
                for k in prefixLen ..< (prefixLen + bMidCount) { raw.append(.added(b[k])) }
            }
        } else {
            // Flat contiguous Int32 LCS table (instead of array-of-arrays) for cache locality.
            let strideM = bMidCount + 1
            var lcs = [Int32](repeating: 0, count: (aMidCount + 1) * strideM)
            for i in stride(from: aMidCount - 1, through: 0, by: -1) {
                let rowOff = i * strideM
                let nextRowOff = rowOff + strideM
                let ai = a[prefixLen + i]
                for j in stride(from: bMidCount - 1, through: 0, by: -1) {
                    if ai == b[prefixLen + j] {
                        lcs[rowOff + j] = lcs[nextRowOff + j + 1] + 1
                    } else {
                        let down = lcs[nextRowOff + j]
                        let right = lcs[rowOff + j + 1]
                        lcs[rowOff + j] = down >= right ? down : right
                    }
                }
            }

            var i = 0
            var j = 0
            while i < aMidCount && j < bMidCount {
                if a[prefixLen + i] == b[prefixLen + j] {
                    raw.append(.same(a[prefixLen + i])); i += 1; j += 1
                } else if lcs[(i + 1) * strideM + j] >= lcs[i * strideM + j + 1] {
                    raw.append(.removed(a[prefixLen + i])); i += 1
                } else {
                    raw.append(.added(b[prefixLen + j])); j += 1
                }
            }
            while i < aMidCount { raw.append(.removed(a[prefixLen + i])); i += 1 }
            while j < bMidCount { raw.append(.added(b[prefixLen + j])); j += 1 }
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

    /// Bounded Myers O(ND) shortest edit script over token slices; returns `nil` if edit distance exceeds `maxD`.
    private static func myersDiff(_ aSlice: ArraySlice<String>, _ bSlice: ArraySlice<String>, maxD: Int) -> [Segment]? {
        let a = Array(aSlice), b = Array(bSlice)
        let n = a.count, m = b.count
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
                while x < n && y < m && a[x] == b[y] {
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
                reversed.append(.same(a[x]))
            }
            if x == prevX {
                y -= 1
                reversed.append(.added(b[y]))
            } else {
                x -= 1
                reversed.append(.removed(a[x]))
            }
        }
        while x > 0 && y > 0 {
            x -= 1; y -= 1
            reversed.append(.same(a[x]))
        }
        return reversed.reversed()
    }

    private static func isChange(_ s: Segment) -> Bool {
        if case .same = s { return false }
        return true
    }
}
