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
    /// The draft's tokens, as they appear in the prompt.
    public let sourceTokens: [Int32]
    /// Most tokens ever guessed at once.
    public let maxDraft: Int
    /// A first token that needs one plain step before any guess: the `§` section mark, whose
    /// chunk number the model has to choose before `§k` can be matched.
    public let skipFirstTokenId: Int32?

    /// The last four tokens written, oldest first.
    public private(set) var emittedHistory: [Int32] = []
    public private(set) var emittedHistoryCount = 0
    /// Where in the draft the next match is expected.
    public private(set) var lookupCursor = 0
    public private(set) var lookupMissStreak = 0
    /// Single steps still owed after a poor round.
    public private(set) var lookupCooldown = 0
    public private(set) var lookupLastAccepted = 0

    public init(sourceTokens: [Int32], maxDraft: Int = 31, skipFirstTokenId: Int32? = nil) {
        self.sourceTokens = sourceTokens
        self.maxDraft = max(0, maxDraft)
        self.skipFirstTokenId = skipFirstTokenId
        emittedHistory.reserveCapacity(4)
    }

    /// Notes a token the model wrote. Call it for every token, in order.
    public mutating func recordEmitted(_ token: Int32) {
        emittedHistoryCount += 1
        if emittedHistory.count == 4 {
            emittedHistory.removeFirst()
        }
        emittedHistory.append(token)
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
                let count = min(maxCount, srcCount - start)
                if count >= 2 {
                    return PromptLookupProposal(drafts: Array(src[start ..< (start + count)]), matchEnd: start)
                }
            }
            return nil
        }

        func findMatch(n: Int, from lo: Int, to hi: Int) -> Int? {
            guard lo < hi else { return nil }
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

        let strongHit = max(4, min(6, maxDraft))
        let minN = (lookupMissStreak == 0 && lookupLastAccepted >= strongHit) ? 2 : 3
        let maxN = min(4, histCount)
        let minAvail = max(2, min(5, maxDraft))
        if maxN >= minN {
            for n in stride(from: maxN, through: minN, by: -1) {
                let forwardLo = max(n, min(lookupCursor, srcCount))
                let localLo = max(n, lookupCursor - 8)
                let localHi = min(srcCount, lookupCursor + 64)
                // Search at/ahead of `lookupCursor` first so repeated phrases advance monotonically;
                // restrict 2-gram lookups to the local window so unrelated bigrams don't misfire.
                let matchPos =
                    findMatch(n: n, from: forwardLo, to: localHi)
                    ?? findMatch(n: n, from: localLo, to: forwardLo)
                    ?? (n >= 3 ? findMatch(n: n, from: n, to: srcCount) : nil)
                if let pos = matchPos {
                    let avail = min(maxCount, srcCount - pos)
                    if avail >= minAvail || (avail >= 2 && pos + avail == srcCount) {
                        return PromptLookupProposal(drafts: Array(src[pos ..< (pos + avail)]), matchEnd: pos)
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
                let avail = min(maxCount, srcCount - pos)
                if avail >= minAvail || (avail >= 2 && pos + avail == srcCount) {
                    return PromptLookupProposal(drafts: Array(src[pos ..< (pos + avail)]), matchEnd: pos)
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
