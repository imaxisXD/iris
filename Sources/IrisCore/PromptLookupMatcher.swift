import Foundation

/// A span of the user's own draft offered as a guess at what the model writes next.
public struct PromptLookupProposal: Equatable, Sendable {
    /// The guessed tokens, copied from the draft.
    public let drafts: [Int32]
    /// Where in the draft the guess starts (the index just past the matched n-gram).
    public let matchEnd: Int

    public init(drafts: [Int32], matchEnd: Int) {
        self.drafts = drafts
        self.matchEnd = matchEnd
    }
}

/// Prompt-Lookup Decoding's proposer: a fix copies most of the draft, so the tokens after the
/// last few the model wrote are usually the tokens that follow them in the draft.
///
/// This is a line-for-line port of `PromptLookupTokenIterator.proposeFromPrompt` and the state
/// around it (`Vendor/mlx-swift-lm/Libraries/MLXLMCommon/PromptLookupTokenIterator.swift`), so
/// the llama.cpp engine proposes exactly what the MLX engine does. Keep the two in step: the
/// tests fuzz this against a copy of the MLX code. The model work (verify, accept, roll back)
/// is not here; the generation driver calls the session for that and reports back.
///
/// How the driver uses it each round:
/// 1. `recordEmitted` for every token the model writes, the first one included.
/// 2. `consumeCooldownIfNeeded`: when true, take a single step.
/// 3. `propose`: nil means take a single step (then `recordSingleStep`).
/// 4. After a verify, `recordVerifyResult`.
public struct PromptLookupMatcher: Sendable {
    private struct TrigramKey: Hashable, Sendable {
        let a: Int32
        let b: Int32
        let c: Int32
    }

    /// The draft's tokens, as they appear in the prompt.
    public let sourceTokens: [Int32]
    /// Most tokens ever guessed at once.
    public let maxDraft: Int
    /// A first token that needs one plain step before any guess: the `§` section mark, whose
    /// chunk number the model has to choose before `§k` can be matched.
    public let skipFirstTokenId: Int32?
    /// Optional chunk boundary marker (`§`) on marked Hybrid Edit Fix prompts. When set:
    /// - emitting `§` clears `lookupCooldown` so jumping to the next chunk doesn't stall;
    /// - unique `§k` headers immediately jump straight to that chunk's body;
    /// - proposed draft spans stop before the next `§` so verify never overshoots a chunk end.
    /// Defaults to `nil` (exact MLX lookup parity).
    public let chunkDelimiterTokenId: Int32?

    /// Pre-built O(1) index of 3-gram end positions (`3 ... sourceTokens.count`, ascending)
    /// for drafts `>= 32` tokens, replacing O(N) linear scans with O(log k) binary search while
    /// preserving the exact lowest-position match semantics.
    private let trigramIndex: [TrigramKey: [Int]]
    /// Sorted indices `i` where `sourceTokens[i] == chunkDelimiterTokenId`.
    private let chunkDelimiterPositions: [Int]

    /// The last four tokens written, oldest first.
    public private(set) var emittedHistory: [Int32] = []
    public private(set) var emittedHistoryCount = 0
    /// Where in the draft the next match is expected.
    public private(set) var lookupCursor = 0
    public private(set) var lookupMissStreak = 0
    /// Single steps still owed after a poor round.
    public private(set) var lookupCooldown = 0
    public private(set) var lookupLastAccepted = 0

    public init(
        sourceTokens: [Int32],
        maxDraft: Int = 31,
        skipFirstTokenId: Int32? = nil,
        chunkDelimiterTokenId: Int32? = nil
    ) {
        self.sourceTokens = sourceTokens
        self.maxDraft = max(0, maxDraft)
        self.skipFirstTokenId = skipFirstTokenId
        self.chunkDelimiterTokenId = chunkDelimiterTokenId
        if sourceTokens.count >= 32 {
            var index: [TrigramKey: [Int]] = [:]
            index.reserveCapacity(sourceTokens.count)
            for pos in 3 ... sourceTokens.count {
                let key = TrigramKey(a: sourceTokens[pos - 3], b: sourceTokens[pos - 2], c: sourceTokens[pos - 1])
                index[key, default: []].append(pos)
            }
            self.trigramIndex = index
        } else {
            self.trigramIndex = [:]
        }
        if let delim = chunkDelimiterTokenId {
            var positions: [Int] = []
            for i in 0 ..< sourceTokens.count where sourceTokens[i] == delim {
                positions.append(i)
            }
            self.chunkDelimiterPositions = positions
        } else {
            self.chunkDelimiterPositions = []
        }
        emittedHistory.reserveCapacity(4)
    }

    /// Notes a token the model wrote. Call it for every token, in order.
    public mutating func recordEmitted(_ token: Int32) {
        emittedHistoryCount += 1
        if emittedHistory.count == 4 {
            emittedHistory.removeFirst()
        }
        emittedHistory.append(token)
        if let delim = chunkDelimiterTokenId, token == delim {
            lookupCooldown = 0
        }
    }

    /// After a round where the guess mostly missed, the next two rounds are plain steps. Returns
    /// true (and uses one up) while such a step is owed.
    public mutating func consumeCooldownIfNeeded() -> Bool {
        guard lookupCooldown > 0 else { return false }
        lookupCooldown -= 1
        return true
    }

    /// The next guess, at most `maxCount` tokens (and never more than `maxDraft`), or nil when
    /// nothing in the draft matches well enough to be worth a verify.
    public func propose(maxCount requestedCount: Int) -> PromptLookupProposal? {
        let maxCount = min(requestedCount, maxDraft)
        let src = sourceTokens
        let srcCount = src.count
        let histCount = emittedHistory.count
        guard srcCount >= 2, emittedHistoryCount >= 1, histCount >= 1, maxCount >= 2 else {
            return nil
        }

        /// Upper bound (`<= srcCount`) for a proposed span starting at `start`, clamping right
        /// before the next `§` chunk delimiter when `chunkDelimiterTokenId` is active.
        func spanEnd(from start: Int) -> (end: Int, hitsChunkOrDraftEnd: Bool) {
            let naturalEnd = min(srcCount, start + maxCount)
            guard !chunkDelimiterPositions.isEmpty else {
                return (naturalEnd, naturalEnd == srcCount)
            }
            // Binary search for the first delimiter index >= start.
            var lo = 0
            var hi = chunkDelimiterPositions.count
            while lo < hi {
                let mid = (lo + hi) >> 1
                if chunkDelimiterPositions[mid] < start {
                    lo = mid + 1
                } else {
                    hi = mid
                }
            }
            if lo < chunkDelimiterPositions.count {
                let delimIdx = chunkDelimiterPositions[lo]
                if delimIdx <= naturalEnd {
                    return (delimIdx, true)
                }
            }
            return (naturalEnd, naturalEnd == srcCount)
        }

        // First round right after prefill: if token 0 matches near the start of the draft,
        // verify the following verbatim span immediately — unless token 0 is a chunk prefix
        // (`§`) where step 1 needs the chunk index digit before jumping straight to `§k`.
        if emittedHistoryCount == 1 {
            let t0 = emittedHistory[0]
            if let skipFirstTokenId, t0 == skipFirstTokenId {
                return nil
            }
            let searchEnd = srcCount < 25 ? 1 : min(6, srcCount - 1)
            for i in 0 ..< searchEnd where src[i] == t0 {
                let start = i + 1
                let (end, _) = spanEnd(from: start)
                if end - start >= 2 {
                    return PromptLookupProposal(drafts: Array(src[start ..< end]), matchEnd: start)
                }
            }
            return nil
        }

        // Chunk-header anchor match for marked Fix: once the model emits a unique `§k` (or `§kk`)
        // header, jump straight to that chunk's body without waiting for a 3-gram inside the text.
        if let delim = chunkDelimiterTokenId, !chunkDelimiterPositions.isEmpty {
            for headerLen in [3, 2] where histCount >= headerLen && emittedHistory[histCount - headerLen] == delim {
                let baseHist = histCount - headerLen
                var uniqueEnd: Int?
                var matches = 0
                for idx in chunkDelimiterPositions {
                    guard idx + headerLen < srcCount else { continue }
                    var ok = true
                    var k = 1
                    while k < headerLen {
                        if src[idx + k] != emittedHistory[baseHist + k] {
                            ok = false
                            break
                        }
                        k += 1
                    }
                    if ok {
                        matches += 1
                        if matches > 1 { break }
                        uniqueEnd = idx + headerLen
                    }
                }
                if matches == 1, let pos = uniqueEnd {
                    let (end, _) = spanEnd(from: pos)
                    if end - pos >= 2 {
                        return PromptLookupProposal(drafts: Array(src[pos ..< end]), matchEnd: pos)
                    }
                }
            }
        }

        func findMatch(n: Int, from lo: Int, to hi: Int) -> Int? {
            guard lo < hi else { return nil }
            if n >= 3 && !trigramIndex.isEmpty {
                let key = TrigramKey(
                    a: emittedHistory[histCount - 3],
                    b: emittedHistory[histCount - 2],
                    c: emittedHistory[histCount - 1])
                guard let positions = trigramIndex[key] else { return nil }
                var l = 0
                var r = positions.count
                while l < r {
                    let mid = (l + r) >> 1
                    if positions[mid] < lo {
                        l = mid + 1
                    } else {
                        r = mid
                    }
                }
                if n == 3 {
                    return (l < positions.count && positions[l] < hi) ? positions[l] : nil
                }
                // n == 4: verify the 4th-from-last token on candidate trigram matches in [lo, hi).
                let tok0 = emittedHistory[histCount - 4]
                var idx = l
                while idx < positions.count {
                    let pos = positions[idx]
                    if pos >= hi { break }
                    if src[pos - 4] == tok0 { return pos }
                    idx += 1
                }
                return nil
            }
            let lastTok = emittedHistory[histCount - 1]
            let baseHist = histCount - n
            var pos = lo
            while pos < hi {
                if src[pos - 1] == lastTok {
                    var ok = true
                    var k = 0
                    while k < n - 1 {
                        if src[pos - n + k] != emittedHistory[baseHist + k] {
                            ok = false
                            break
                        }
                        k += 1
                    }
                    if ok { return pos }
                }
                pos += 1
            }
            return nil
        }

        let strongHit = max(4, min(6, maxCount))
        let minN = (lookupMissStreak == 0 && lookupLastAccepted >= strongHit) ? 2 : 3
        let maxN = min(4, histCount)
        let minAvail = max(2, min(5, maxCount))
        if maxN >= minN {
            for n in stride(from: maxN, through: minN, by: -1) {
                let forwardLo = max(n, min(lookupCursor, srcCount))
                let localLo = max(n, lookupCursor - 8)
                let localHi = min(srcCount, lookupCursor + 64)
                // Search at/ahead of `lookupCursor` first so repeated phrases advance monotonically;
                // restrict 2-gram lookups to the local window so unrelated bigrams don't misfire.
                // On global 3/4-gram fallback, search strictly forward `[localHi, srcCount)` before
                // wrapping to `[n, localLo)` so skipped >64-token paragraphs don't snap cursor backward.
                let matchPos =
                    findMatch(n: n, from: forwardLo, to: localHi)
                    ?? findMatch(n: n, from: localLo, to: forwardLo)
                    ?? (n >= 3
                        ? (findMatch(n: n, from: localHi, to: srcCount) ?? findMatch(n: n, from: n, to: localLo))
                        : nil)
                if let pos = matchPos {
                    let (end, hitsEnd) = spanEnd(from: pos)
                    let avail = end - pos
                    if avail >= minAvail || (avail >= 2 && hitsEnd) {
                        return PromptLookupProposal(drafts: Array(src[pos ..< end]), matchEnd: pos)
                    }
                }
            }
        }

        // 1-gram continuation right at the expected cursor immediately after a strong PLD hit
        // so a single-token typo fix resumes full-speed PLD on the very next round.
        if lookupMissStreak == 0, lookupLastAccepted >= strongHit, lookupCursor >= 1,
            lookupCursor < srcCount
        {
            let lastTok = emittedHistory[histCount - 1]
            let searchLo = max(1, lookupCursor - 2)
            let searchHi = min(srcCount, lookupCursor + 4)
            for pos in searchLo ..< searchHi where src[pos - 1] == lastTok {
                let (end, hitsEnd) = spanEnd(from: pos)
                let avail = end - pos
                if avail >= minAvail || (avail >= 2 && hitsEnd) {
                    return PromptLookupProposal(drafts: Array(src[pos ..< end]), matchEnd: pos)
                }
            }
        }

        return nil
    }

    /// Notes a plain one-token step (no guess was verified this round). `recordEmitted` is
    /// still called for the token it produced.
    public mutating func recordSingleStep() {
        lookupCursor = min(sourceTokens.count, lookupCursor + 1)
        if lookupMissStreak > 0 {
            lookupMissStreak = max(0, lookupMissStreak - 1)
        }
    }

    /// Notes how a verify went: `accepted` of the `drafted` guessed tokens were what the model
    /// would have written, for the proposal that started at `matchEnd`.
    public mutating func recordVerifyResult(accepted: Int, drafted: Int, matchEnd: Int) {
        lookupLastAccepted = accepted
        if accepted > 0 {
            lookupCursor = matchEnd + accepted + 1
            lookupMissStreak = 0
        } else {
            lookupMissStreak += 1
        }
        // Short cooldown (2 single compiled steps) on typo clusters / heavy rewrites
        // avoids back-to-back low-accept verify rounds while resuming quickly after a fix.
        if accepted < 3 && accepted < drafted {
            lookupCooldown = 2
        }
    }

    /// The part of the draft that is safe to guess from: everything before the first control or
    /// end-of-generation token. A guess must never propose one of those.
    public static func sanitizeLookupSource(_ tokens: [Int32], isControlOrEOG: (Int32) -> Bool) -> [Int32] {
        Array(tokens.prefix { !isControlOrEOG($0) })
    }
}
