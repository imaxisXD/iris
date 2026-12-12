import Foundation
import Testing
@testable import IrisCore

@Suite struct PromptLookupMatcherTests {
    /// Linear-scan reference for `PromptLookupMatcher` (no trigram index) to verify our O(1)
    /// 3-gram hash index produces 100% bit-exact proposals on long & repetitive drafts.
    private static func linearFindMatch(
        src: [Int32], hist: [Int32], n: Int, from lo: Int, to hi: Int
    ) -> Int? {
        guard lo < hi else { return nil }
        let histCount = hist.count
        let lastTok = hist[histCount - 1]
        let baseHist = histCount - n
        var pos = lo
        while pos < hi {
            if src[pos - 1] == lastTok {
                var ok = true
                for k in 0 ..< (n - 1) where src[pos - n + k] != hist[baseHist + k] {
                    ok = false
                    break
                }
                if ok { return pos }
            }
            pos += 1
        }
        return nil
    }

    @Test func trigramIndexMatchesLinearScanExactlyOnLongRepetitiveDrafts() {
        // 400-token draft with heavy phrase repetition (triggers trigramIndex >= 32 and multi-hit buckets).
        var rng: UInt64 = 0x5EED_CAFE_1234_5678
        func nextInt(_ bound: Int) -> Int {
            rng = rng &* 6364136223846793005 &+ 1442695040888963407
            return Int((rng >> 33) % UInt64(bound))
        }
        var src: [Int32] = []
        let motif: [Int32] = [10, 11, 12, 13, 14, 15]
        for i in 0 ..< 400 {
            if i % 25 < motif.count {
                src.append(motif[i % 25])
            } else {
                src.append(Int32(20 + nextInt(40)))
            }
        }
        var matcher = PromptLookupMatcher(sourceTokens: src, maxDraft: 16)
        // Drive matcher through 120 random cursor / history states and compare against linear scan.
        matcher.recordEmitted(src[0])
        for step in 0 ..< 120 {
            let pick = 4 + nextInt(src.count - 12)
            // Feed a 4-token window from `src` (sometimes with a perturbed 4th-back token to test 3-gram fallback).
            let perturb4th = step % 3 == 0
            matcher.recordEmitted(perturb4th ? 999 : src[pick - 4])
            matcher.recordEmitted(src[pick - 3])
            matcher.recordEmitted(src[pick - 2])
            matcher.recordEmitted(src[pick - 1])

            let got = matcher.propose(maxCount: 16)
            let hist = matcher.emittedHistory
            let cursor = matcher.lookupCursor
            let minN = (matcher.lookupMissStreak == 0 && matcher.lookupLastAccepted >= 6) ? 2 : 3
            var expected: PromptLookupProposal?
            for n in stride(from: min(4, hist.count), through: minN, by: -1) {
                let forwardLo = max(n, min(cursor, src.count))
                let localLo = max(n, cursor - 8)
                let localHi = min(src.count, cursor + 64)
                let pos =
                    Self.linearFindMatch(src: src, hist: hist, n: n, from: forwardLo, to: localHi)
                    ?? Self.linearFindMatch(src: src, hist: hist, n: n, from: localLo, to: forwardLo)
                    ?? (n >= 3
                        ? (Self.linearFindMatch(src: src, hist: hist, n: n, from: localHi, to: src.count)
                            ?? Self.linearFindMatch(src: src, hist: hist, n: n, from: n, to: localLo))
                        : nil)
                if let pos {
                    let avail = min(16, src.count - pos)
                    if avail >= 5 || (avail >= 2 && pos + avail == src.count) {
                        expected = PromptLookupProposal(drafts: Array(src[pos ..< (pos + avail)]), matchEnd: pos)
                        break
                    }
                }
            }
            #expect(got == expected, "mismatch at step \(step), cursor=\(cursor)")
            if let got {
                matcher.recordVerifyResult(accepted: min(6, got.drafts.count), drafted: got.drafts.count, matchEnd: got.matchEnd)
            } else {
                matcher.recordSingleStep()
            }
        }
    }

    @Test func chunkAwareAnchorJumpClampingAndCooldownReset() {
        let sec: Int32 = 500 // `§`
        let d1: Int32 = 501  // `1`
        let d2: Int32 = 502  // `2`
        let d3: Int32 = 503  // `3`
        // Draft with 3 marked chunks:
        // §1 [10..15] §2 [20..27] §3 [30..35]
        let src: [Int32] = [
            sec, d1, 10, 11, 12, 13, 14, 15,
            sec, d2, 20, 21, 22, 23, 24, 25, 26, 27,
            sec, d3, 30, 31, 32, 33, 34, 35,
        ]
        var matcher = PromptLookupMatcher(
            sourceTokens: src, maxDraft: 16, skipFirstTokenId: sec, chunkDelimiterTokenId: sec)

        // Token 0 is `§`: skipFirstTokenId forces one plain step to let the model pick the chunk index.
        matcher.recordEmitted(sec)
        #expect(matcher.propose(maxCount: 16) == nil)
        matcher.recordSingleStep()

        // Token 1 is `2` (`§2` is unique): anchor jumps straight to chunk 2 body and clamps BEFORE `§3`!
        matcher.recordEmitted(d2)
        let chunk2 = matcher.propose(maxCount: 16)
        #expect(chunk2 != nil)
        #expect(chunk2?.drafts == [20, 21, 22, 23, 24, 25, 26, 27])
        #expect(chunk2?.drafts.contains(sec) == false)

        // Simulate a poor verify near the end of chunk 2 that sets lookupCooldown = 2.
        matcher.recordVerifyResult(accepted: 1, drafted: 8, matchEnd: chunk2!.matchEnd)
        #expect(matcher.lookupCooldown == 2)

        // Emitting `§` to start chunk 3 immediately resets cooldown to 0!
        matcher.recordEmitted(sec)
        #expect(matcher.lookupCooldown == 0)

        // Emitting `3` immediately jumps to chunk 3 body up to draft end.
        matcher.recordEmitted(d3)
        let chunk3 = matcher.propose(maxCount: 16)
        #expect(chunk3?.drafts == [30, 31, 32, 33, 34, 35])
    }

    @Test func chunkAnchorWaitsWhenPrefixIsAmbiguousAcrossMultiDigitChunks() {
        let sec: Int32 = 500
        let d1: Int32 = 501
        let d0: Int32 = 5000
        let sp: Int32 = 5001
        // Chunk `§1 ` and chunk `§10 `: `[§, 1]` matches both, so it waits for `[§, 1, sp]` (unique!).
        let src: [Int32] = [
            sec, d1, sp, 10, 11, 12, 13, 14,
            sec, d1, d0, sp, 20, 21, 22, 23, 24,
        ]
        var matcher = PromptLookupMatcher(
            sourceTokens: src, maxDraft: 16, skipFirstTokenId: sec, chunkDelimiterTokenId: sec)
        matcher.recordEmitted(sec)
        matcher.recordSingleStep()
        matcher.recordEmitted(d1)
        // Ambiguous `[§, 1]` must NOT guess wrong chunk.
        #expect(matcher.propose(maxCount: 16) == nil)
        matcher.recordSingleStep()
        // Now `[§, 1, sp]` is unique -> jumps straight into chunk `§1 `!
        matcher.recordEmitted(sp)
        let proposal = matcher.propose(maxCount: 16)
        #expect(proposal?.drafts == [10, 11, 12, 13, 14])
        #expect(proposal?.drafts.contains(sec) == false)
    }

    @Test func proposeRespectsSmallerRequestedMaxCountForMinAvailAndStrongHit() {
        // Tone AIMD starts with requested maxCount = 4 even when maxDraft = 24.
        let src: [Int32] = (100..<140).map(Int32.init)
        var matcher = PromptLookupMatcher(sourceTokens: src, maxDraft: 24)
        matcher.recordEmitted(src[0])
        matcher.recordSingleStep()
        matcher.recordEmitted(src[1])
        matcher.recordSingleStep()
        matcher.recordEmitted(src[2])
        matcher.recordSingleStep()

        // Must propose 4 tokens (minAvail uses effective maxCount = 4, not maxDraft = 24).
        let p1 = matcher.propose(maxCount: 4)
        #expect(p1 != nil)
        #expect(p1?.drafts == Array(src[3..<7]))
        matcher.recordVerifyResult(accepted: 4, drafted: 4, matchEnd: 3)
        // Accepting 4/4 when maxCount == 4 satisfies strongHit (4) -> unlocks 2-gram continuation!
        matcher.recordEmitted(src[7])
        matcher.recordEmitted(src[8])
        let p2 = matcher.propose(maxCount: 4)
        #expect(p2 != nil)
        #expect(p2?.drafts == Array(src[9..<13]))
    }
}
